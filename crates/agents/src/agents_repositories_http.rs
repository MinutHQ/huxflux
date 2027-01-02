use axum::{Extension, extract::State};
use huxflux_kernel::{MachineId, RepositoryId};
use huxflux_machines::Live;
use huxflux_policy::Caller;
use huxflux_web::{Body, Command, Failed, Id, Reply, Web};
use huxflux_workspaces::check_folder_there;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::commands::{add_repository::add_repository, remove_repository::remove_repository};

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(add)).routes(routes!(remove))
}

#[derive(Debug, Deserialize, ToSchema)]
struct NewRepository {
    name: String,
    /// Without one, it can only be used on machines that have a folder for it.
    url: Option<String>,
    /// Where a machine already has a copy.
    folder: Option<FolderOnMachine>,
}

#[derive(Debug, Deserialize, ToSchema)]
struct FolderOnMachine {
    machine: MachineId,
    /// The full path on that machine.
    folder: String,
}

#[derive(Debug, Serialize, ToSchema)]
struct AddedRepository {
    id: RepositoryId,
    /// Why nobody knows whether the folder exists, for the user. Missing if it does, or if there is none.
    folder_unchecked: Option<String>,
}

/// Add a repository. One that was removed comes back, known by its address or folder, with its settings and the chats
/// that were archived with it. Fails with `folder_missing` or `folder_closed` if the folder isn't there or can't be read.
/// If the machine can't say it now, the repository is added, and `folder_unchecked` says why.
#[utoipa::path(post, path = "/v1/repositories", tag = "workspaces", request_body = NewRepository,
    responses((status = 200, body = AddedRepository)))]
async fn add(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(live): Extension<Live>,
    Body(new, command): Body<NewRepository>,
) -> Result<Reply, Failed> {
    caller.require_user()?;
    let folder_unchecked = match &new.folder {
        Some(FolderOnMachine { machine, folder }) => check_folder_there(&live, *machine, folder).await?,
        None => None,
    };
    web.run(command, move |tx| {
        let folder = new.folder.as_ref().map(|place| (place.machine, place.folder.as_str()));
        let id = add_repository(tx, caller, &new.name, new.url.as_deref(), folder)?;
        Ok(AddedRepository { id, folder_unchecked })
    })
    .await
}

/// Remove a repository from the list and archive its chats. Nothing on any machine is deleted.
///
/// Its chats can be restored one by one. Adding the repository again brings all of them back.
#[utoipa::path(delete, path = "/v1/repositories/{id}", tag = "workspaces",
    params(("id" = RepositoryId, Path)), responses((status = 204)))]
async fn remove(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<RepositoryId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| remove_repository(tx, caller, id)).await
}
