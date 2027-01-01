use axum::{Extension, Json, extract::State};
use huxflux_kernel::{MachineId, RepositoryId};
use huxflux_policy::Caller;
use huxflux_web::{Body, Created, Failed, Id, Reply, Snapshot, Web};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    commands::{
        add_repository::add_repository, change_repository::change_repository,
        set_repository_folder::set_repository_folder, set_run_script::set_run_script,
        set_setup_script::set_setup_script,
    },
    workspaces_model::Repository,
    workspaces_queries,
    workspaces_setup::SetupScript,
};

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(list, add))
        .routes(routes!(change))
        .routes(routes!(set_folder))
        .routes(routes!(get_script, set_script))
        .routes(routes!(get_run_script, change_run_script))
}

#[derive(Debug, Deserialize, ToSchema)]
struct NewRepository {
    name: String,
    /// Without one, it can only be used on machines that have a folder for it.
    url: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
struct NewFolder {
    machine: MachineId,
    /// The full path on that machine.
    folder: String,
}

/// Everything that can be changed about a repository. What you leave out is removed.
#[derive(Debug, Deserialize, ToSchema)]
struct RepositoryContent {
    name: String,
    /// Where new work starts, such as `develop` or `upstream/main`. Without one, it is the main line.
    base: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, ToSchema)]
struct RunScript {
    script: String,
}

/// List the repositories.
#[utoipa::path(get, path = "/v1/repositories", tag = "workspaces",
    responses((status = 200, body = Snapshot<Vec<Repository>>)))]
async fn list(State(web): State<Web>) -> Result<Json<Snapshot<Vec<Repository>>>, Failed> {
    web.read(workspaces_queries::repositories).await
}

/// Add a repository.
#[utoipa::path(post, path = "/v1/repositories", tag = "workspaces", request_body = NewRepository,
    responses((status = 200, body = Created<RepositoryId>)))]
async fn add(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(new, command): Body<NewRepository>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| Ok(Created { id: add_repository(tx, caller, &new.name, new.url.as_deref())? }))
        .await
}

/// Change the name of a repository, and where new work in it starts.
///
/// The name is only shown, so nothing on a machine changes. Work that is going on keeps the base it has.
#[utoipa::path(put, path = "/v1/repositories/{id}", tag = "workspaces",
    params(("id" = RepositoryId, Path)), request_body = RepositoryContent, responses((status = 204)))]
async fn change(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<RepositoryId>,
    Body(RepositoryContent { name, base }, command): Body<RepositoryContent>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| change_repository(tx, caller, id, &name, base.as_deref())).await
}

/// Say where a machine already has a copy of the repository.
#[utoipa::path(post, path = "/v1/repositories/{id}/folder", tag = "workspaces",
    params(("id" = RepositoryId, Path)), request_body = NewFolder, responses((status = 204)))]
async fn set_folder(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<RepositoryId>,
    Body(new, command): Body<NewFolder>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| set_repository_folder(tx, caller, id, new.machine, &new.folder)).await
}

/// Get the script that makes new workspaces of the repository usable, if there is one.
#[utoipa::path(get, path = "/v1/repositories/{id}/setup", tag = "workspaces",
    params(("id" = RepositoryId, Path)), responses((status = 200, body = Snapshot<Option<SetupScript>>)))]
async fn get_script(
    State(web): State<Web>,
    Id(id): Id<RepositoryId>,
) -> Result<Json<Snapshot<Option<SetupScript>>>, Failed> {
    web.read(move |connection| workspaces_queries::setup_script(connection, id)).await
}

/// Set the script that makes new workspaces of the repository usable, such as by installing packages.
///
/// It has the same limits as the agent. An empty one removes it.
#[utoipa::path(post, path = "/v1/repositories/{id}/setup", tag = "workspaces",
    params(("id" = RepositoryId, Path)), request_body = SetupScript, responses((status = 204)))]
async fn set_script(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<RepositoryId>,
    Body(script, command): Body<SetupScript>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| set_setup_script(tx, caller, id, script)).await
}

/// Get the script that starts the program in a workspace of the repository, if there is one.
#[utoipa::path(get, path = "/v1/repositories/{id}/run-script", tag = "workspaces",
    params(("id" = RepositoryId, Path)), responses((status = 200, body = Snapshot<Option<RunScript>>)))]
async fn get_run_script(
    State(web): State<Web>,
    Id(id): Id<RepositoryId>,
) -> Result<Json<Snapshot<Option<RunScript>>>, Failed> {
    web.read(move |connection| {
        Ok(workspaces_queries::run_script(connection, id)?.map(|script| RunScript { script }))
    })
    .await
}

/// Set the script that starts the program in a workspace, such as a development server. An empty one removes it.
///
/// It runs when a terminal is opened with `"runs": "run_script"`, and ends with that terminal.
#[utoipa::path(post, path = "/v1/repositories/{id}/run-script", tag = "workspaces",
    params(("id" = RepositoryId, Path)), request_body = RunScript, responses((status = 204)))]
async fn change_run_script(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<RepositoryId>,
    Body(RunScript { script }, command): Body<RunScript>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| set_run_script(tx, caller, id, &script)).await
}
