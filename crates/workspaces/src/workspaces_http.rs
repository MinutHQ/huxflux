use axum::{Extension, Json, extract::State};
use huxflux_kernel::{Error, MachineId, MergeId, RepositoryId, WorkspaceId};
use huxflux_policy::{Attempted, Caller};
use huxflux_web::{Body, Command, Created, Failed, Id, Reply, Snapshot, Web};
use rusqlite::Connection;
use serde::Deserialize;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    commands::{
        add_repository::add_repository, merge_work::merge_work, read_changes::read_changes,
        remove_workspace::remove_workspace, set_repository_folder::set_repository_folder,
    },
    workspaces_changes::ChangedFiles,
    workspaces_merges::{Merge, NewMerge},
    workspaces_model::{Repository, Work, Workspace},
    workspaces_queries,
};

pub fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(list_repositories, add))
        .routes(routes!(set_folder))
        .routes(routes!(list))
        .routes(routes!(get))
        .routes(routes!(work))
        .routes(routes!(remove))
        .routes(routes!(changes))
        .routes(routes!(read))
        .routes(routes!(list_merges, merge))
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

#[derive(Debug, Deserialize, ToSchema)]
struct RemoveWorkspace {
    #[serde(default)]
    discard_changes: bool,
}

/// List the repositories.
#[utoipa::path(get, path = "/v1/repositories", tag = "workspaces",
    responses((status = 200, body = Snapshot<Vec<Repository>>)))]
async fn list_repositories(State(web): State<Web>) -> Result<Json<Snapshot<Vec<Repository>>>, Failed> {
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

/// List the workspaces, without those that were removed.
#[utoipa::path(get, path = "/v1/workspaces", tag = "workspaces",
    responses((status = 200, body = Snapshot<Vec<Workspace>>)))]
async fn list(State(web): State<Web>) -> Result<Json<Snapshot<Vec<Workspace>>>, Failed> {
    web.read(workspaces_queries::workspaces).await
}

/// Get one workspace.
#[utoipa::path(get, path = "/v1/workspaces/{id}", tag = "workspaces",
    params(("id" = WorkspaceId, Path)), responses((status = 200, body = Snapshot<Workspace>)))]
async fn get(State(web): State<Web>, Id(id): Id<WorkspaceId>) -> Result<Json<Snapshot<Workspace>>, Failed> {
    web.read(move |connection| find(connection, id)).await
}

fn find(connection: &Connection, id: WorkspaceId) -> huxflux_kernel::Result<Workspace> {
    workspaces_queries::workspace(connection, id)?
        .ok_or_else(|| Error::not_found("workspace_not_found", "There is no such workspace."))
}

/// List the files that differ from what the work started from, as its machine last read them.
///
/// To keep it up to date, follow the events with `show` set to this workspace.
#[utoipa::path(get, path = "/v1/workspaces/{id}/changes", tag = "workspaces",
    params(("id" = WorkspaceId, Path)), responses((status = 200, body = Snapshot<ChangedFiles>)))]
async fn changes(
    State(web): State<Web>,
    Id(id): Id<WorkspaceId>,
) -> Result<Json<Snapshot<ChangedFiles>>, Failed> {
    web.read(move |connection| {
        find(connection, id)?;
        workspaces_queries::changed_files(connection, id)
    })
    .await
}

/// List every line that work in the workspace was on, and what was sent from it to other places.
#[utoipa::path(get, path = "/v1/workspaces/{id}/work", tag = "workspaces",
    params(("id" = WorkspaceId, Path)), responses((status = 200, body = Snapshot<Work>)))]
async fn work(State(web): State<Web>, Id(id): Id<WorkspaceId>) -> Result<Json<Snapshot<Work>>, Failed> {
    web.read(move |connection| {
        workspaces_queries::workspace(connection, id)?
            .ok_or_else(|| Error::not_found("workspace_not_found", "There is no such workspace."))?;
        workspaces_queries::work_in(connection, id)
    })
    .await
}

/// Read the changed files again now. A `workspace.changes` event follows, also if nothing is new.
#[utoipa::path(post, path = "/v1/workspaces/{id}/changes/read", tag = "workspaces",
    params(("id" = WorkspaceId, Path)), responses((status = 204)))]
async fn read(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<WorkspaceId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| read_changes(tx, caller, id)).await
}

/// Remove a workspace. Its machine refuses if changes would be lost, unless they are to be discarded.
#[utoipa::path(post, path = "/v1/workspaces/{id}/remove", tag = "workspaces",
    params(("id" = WorkspaceId, Path)), request_body = RemoveWorkspace, responses((status = 204)))]
async fn remove(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<WorkspaceId>,
    Body(content, command): Body<RemoveWorkspace>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| remove_workspace(tx, caller, id, content.discard_changes)).await
}

/// List the merges of the work in a workspace, newest first.
#[utoipa::path(get, path = "/v1/workspaces/{id}/merges", tag = "workspaces",
    params(("id" = WorkspaceId, Path)), responses((status = 200, body = Snapshot<Vec<Merge>>)))]
async fn list_merges(
    State(web): State<Web>,
    Id(id): Id<WorkspaceId>,
) -> Result<Json<Snapshot<Vec<Merge>>>, Failed> {
    web.read(move |connection| {
        find(connection, id)?;
        workspaces_queries::merges(connection, id)
    })
    .await
}

/// Merge the work into another line of its repository. A `workspace.merge_changed` event has the result.
///
/// Conflicts change nothing. No files are changed in any workspace, so the line must not be open in one.
#[utoipa::path(post, path = "/v1/workspaces/{id}/merges", tag = "workspaces", request_body = NewMerge,
    params(("id" = WorkspaceId, Path)), responses((status = 200, body = Created<MergeId>)))]
async fn merge(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<WorkspaceId>,
    Body(new, command): Body<NewMerge>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| match merge_work(tx, caller, id, new, Vec::new())? {
        Attempted::Done(id) => Ok(Created { id }),
        // Only agents need permission, and they don't use this API.
        Attempted::NotAllowed(_) => Err(Error::denied("not_allowed", "The policy doesn't allow this.")),
    })
    .await
}
