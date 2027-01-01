use axum::{Extension, Json, extract::State};
use huxflux_kernel::{Error, MachineId, RepositoryId, Result, WorkspaceId};
use huxflux_machines::Live;
use huxflux_policy::Caller;
use huxflux_protocol::{
    FIND_FILES, FIND_IN_REPOSITORY, FileContent, FindFiles, FindInRepository, FolderList, FoundFiles,
    LIST_FOLDER, READ_FILE, WorkspacePath,
};
use huxflux_web::{Failed, Id, Query, Web};
use huxflux_workspaces::{repository, source};
use rusqlite::Connection;
use serde::Deserialize;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::workbench_place::{PATIENCE, Place};

const LONGEST_PATH: usize = 4096;
const FOUND: usize = 50;

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(folder))
        .routes(routes!(file))
        .routes(routes!(search))
        .routes(routes!(search_before))
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct InFolder {
    /// From the top of the workspace, such as `src/app`. Without it, the top.
    #[serde(default)]
    path: String,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct OfFile {
    /// From the top of the workspace, such as `src/main.rs`.
    path: String,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct Search {
    /// Words that the path must have, in any order.
    #[serde(default)]
    text: String,
    /// At most 200.
    limit: Option<usize>,
    /// Also folders, for a message that names one.
    #[serde(default)]
    folders: bool,
}

impl Search {
    fn checked(self) -> Result<huxflux_protocol::Search> {
        let Self { text, limit, folders } = self;
        Ok(huxflux_protocol::Search { text: checked(text)?, limit: limit.unwrap_or(FOUND), folders })
    }
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct Before {
    machine: MachineId,
    /// Where the work would start, such as a branch. Without it, at the main one.
    base: Option<String>,
}

/// List what is in one folder of a workspace, as it is now on its machine.
#[utoipa::path(get, path = "/v1/workspaces/{id}/folder", tag = "workbench",
    params(("id" = WorkspaceId, Path), InFolder), responses((status = 200, body = FolderList)))]
async fn folder(
    State(web): State<Web>,
    Extension(live): Extension<Live>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<WorkspaceId>,
    Query(InFolder { path }): Query<InFolder>,
) -> Result<Json<FolderList>, Failed> {
    let place = Place::find(&web, live, caller, id).await?;
    place.wake(&web).await?;
    let content = WorkspacePath { workspace: id, path: checked(path)? };
    Ok(Json(place.ask(LIST_FOLDER, &content, PATIENCE).await?))
}

/// Read a file of a workspace, as it is now on its machine. Long texts are cut.
#[utoipa::path(get, path = "/v1/workspaces/{id}/file", tag = "workbench",
    params(("id" = WorkspaceId, Path), OfFile), responses((status = 200, body = FileContent)))]
async fn file(
    State(web): State<Web>,
    Extension(live): Extension<Live>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<WorkspaceId>,
    Query(OfFile { path }): Query<OfFile>,
) -> Result<Json<FileContent>, Failed> {
    let place = Place::find(&web, live, caller, id).await?;
    place.wake(&web).await?;
    let content = WorkspacePath { workspace: id, path: checked(path)? };
    Ok(Json(place.ask(READ_FILE, &content, PATIENCE).await?))
}

/// Find files of a workspace by their path. Leaves out what version control ignores.
#[utoipa::path(get, path = "/v1/workspaces/{id}/files", tag = "workbench",
    params(("id" = WorkspaceId, Path), Search), responses((status = 200, body = FoundFiles)))]
async fn search(
    State(web): State<Web>,
    Extension(live): Extension<Live>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<WorkspaceId>,
    Query(search): Query<Search>,
) -> Result<Json<FoundFiles>, Failed> {
    let place = Place::find(&web, live, caller, id).await?;
    place.wake(&web).await?;
    let content = FindFiles { workspace: id, search: search.checked()? };
    Ok(Json(place.ask(FIND_FILES, &content, PATIENCE).await?))
}

/// Find files of a repository that no agent works in yet, to name them in a first message.
///
/// From the copy that the machine has. Nothing is downloaded, so it can be old, or missing (`no_copy_on_machine`).
#[utoipa::path(get, path = "/v1/repositories/{id}/files", tag = "workbench",
    params(("id" = RepositoryId, Path), Before, Search), responses((status = 200, body = FoundFiles)))]
async fn search_before(
    State(web): State<Web>,
    Extension(live): Extension<Live>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<RepositoryId>,
    Query(Before { machine, base }): Query<Before>,
    Query(search): Query<Search>,
) -> Result<Json<FoundFiles>, Failed> {
    caller.require_user()?;
    let search = search.checked()?;
    let base = base.map(checked).transpose()?;
    let read = move |connection: &Connection| {
        Ok((source(connection, machine, id)?, repository(connection, id)?.base))
    };
    let (repository, usual) = web.store.read(read).await?;
    let base = base.or(usual);
    let content = FindInRepository { repository, base, search };
    Ok(Json(live.ask(machine, FIND_IN_REPOSITORY, &content, PATIENCE).await?))
}

fn checked(text: String) -> Result<String> {
    if text.len() > LONGEST_PATH {
        return Err(Error::invalid("invalid_path", "This is too long for a path."));
    }
    Ok(text)
}
