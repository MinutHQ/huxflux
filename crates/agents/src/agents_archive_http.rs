use axum::{Extension, extract::State};
use huxflux_kernel::{AgentId, RepositoryId};
use huxflux_policy::Caller;
use huxflux_web::{Command, Failed, Id, Query, Reply, Web};
use serde::Deserialize;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::commands::{
    archive_agent::archive_agent, delete_agent::delete_agent, pin_agent::pin_agent,
    remove_repository::remove_repository, restore_agent::restore_agent,
};

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(archive))
        .routes(routes!(restore))
        .routes(routes!(pin))
        .routes(routes!(unpin))
        .routes(routes!(delete))
        .routes(routes!(forget_repository))
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct Deleting {
    /// Also delete work that is nowhere else. Get `/v1/workspaces/{id}/unsaved` first to warn the user.
    #[serde(default)]
    discard_changes: bool,
}

/// Put a chat away. What it does is stopped, and everything stays as it is until it is restored.
///
/// It is no longer in the list of agents and starts nothing. A message from the user brings it back.
#[utoipa::path(post, path = "/v1/agents/{id}/archive", tag = "agents", params(("id" = AgentId, Path)),
    responses((status = 204)))]
async fn archive(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<AgentId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| archive_agent(tx, caller, id)).await
}

/// Bring an archived chat back. Messages that waited in its queue are sent now.
#[utoipa::path(post, path = "/v1/agents/{id}/restore", tag = "agents", params(("id" = AgentId, Path)),
    responses((status = 204)))]
async fn restore(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<AgentId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| restore_agent(tx, caller, id)).await
}

/// Pin a chat, on all devices.
#[utoipa::path(post, path = "/v1/agents/{id}/pin", tag = "agents", params(("id" = AgentId, Path)),
    responses((status = 204)))]
async fn pin(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<AgentId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| pin_agent(tx, caller, id, true)).await
}

/// Unpin a chat.
#[utoipa::path(post, path = "/v1/agents/{id}/unpin", tag = "agents", params(("id" = AgentId, Path)),
    responses((status = 204)))]
async fn unpin(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<AgentId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| pin_agent(tx, caller, id, false)).await
}

/// Delete a chat and its workspace, which can't be undone. It is archived with `is_deleting` until its machine did that.
/// Then `agent.deleted` comes, or `agent.deleting_failed` if work would be lost. The user's own folder and the agents
/// that it started stay.
#[utoipa::path(delete, path = "/v1/agents/{id}", tag = "agents", params(("id" = AgentId, Path), Deleting),
    responses((status = 204)))]
async fn delete(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<AgentId>,
    Query(deleting): Query<Deleting>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| delete_agent(tx, caller, id, deleting.discard_changes)).await
}

/// Remove a repository from the list and archive its chats. Nothing on any machine is deleted.
///
/// Its chats can be restored. Adding the same address again brings the repository back.
#[utoipa::path(delete, path = "/v1/repositories/{id}", tag = "workspaces",
    params(("id" = RepositoryId, Path)), responses((status = 204)))]
async fn forget_repository(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<RepositoryId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| remove_repository(tx, caller, id)).await
}
