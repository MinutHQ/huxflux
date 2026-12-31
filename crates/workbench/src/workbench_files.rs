use axum::{Extension, Json, extract::State};
use huxflux_kernel::{Error, Result, WorkspaceId};
use huxflux_machines::Live;
use huxflux_policy::Caller;
use huxflux_protocol::{
    FIND_FILES, FileContent, FindFiles, FolderList, FoundFiles, LIST_FOLDER, READ_FILE, WorkspacePath,
};
use huxflux_web::{Failed, Id, Query, Web};
use serde::Deserialize;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::workbench_place::{PATIENCE, Place};

const LONGEST_PATH: usize = 4096;
const FOUND: usize = 50;

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(folder)).routes(routes!(file)).routes(routes!(search))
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
    Query(Search { text, limit }): Query<Search>,
) -> Result<Json<FoundFiles>, Failed> {
    let place = Place::find(&web, live, caller, id).await?;
    place.wake(&web).await?;
    let content = FindFiles { workspace: id, text: checked(text)?, limit: limit.unwrap_or(FOUND) };
    Ok(Json(place.ask(FIND_FILES, &content, PATIENCE).await?))
}

fn checked(text: String) -> Result<String> {
    if text.len() > LONGEST_PATH {
        return Err(Error::invalid("invalid_path", "This is too long for a path."));
    }
    Ok(text)
}
