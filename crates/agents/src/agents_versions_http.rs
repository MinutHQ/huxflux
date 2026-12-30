use axum::{Extension, Json, extract::State};
use huxflux_kernel::{AgentId, EntryId, VersionId};
use huxflux_policy::Caller;
use huxflux_web::{Body, Created, Failed, Id, Reply, Snapshot, Web};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    agents_copies::NewCopy,
    agents_queries::{points, versions},
    agents_versions::{Point, Version},
    commands::{copy_agent::copy_agent, go_back::go_back, open_version::open_version},
};

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(get_points))
        .routes(routes!(get_versions, change_version))
        .routes(routes!(return_to))
        .routes(routes!(copy))
}

#[derive(Debug, Deserialize, ToSchema)]
struct GoBack {
    /// A message from the list of points. It leaves the conversation too, so that it can be sent in other words.
    to: EntryId,
    /// Whether the files go back to that moment as well. Commits and branches always stay.
    files: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
struct OpenVersion {
    version: VersionId,
    /// Whether the files become what they were then as well.
    files: bool,
}

#[derive(Debug, Serialize, ToSchema)]
struct Left {
    /// The conversation as it was until now. Missing if nothing in it would be lost.
    version: Option<VersionId>,
}

/// List the messages that the conversation can go back to, oldest first.
#[utoipa::path(get, path = "/v1/agents/{id}/points", tag = "agents", params(("id" = AgentId, Path)),
    responses((status = 200, body = Snapshot<Vec<Point>>)))]
async fn get_points(
    State(web): State<Web>,
    Id(id): Id<AgentId>,
) -> Result<Json<Snapshot<Vec<Point>>>, Failed> {
    web.read(move |connection| points(connection, id)).await
}

/// Go back to just before a message. What was said and done since stays as a version, which can be opened again.
/// If the files change too, the agent is `going_back` until its machine has changed them.
#[utoipa::path(post, path = "/v1/agents/{id}/go-back", tag = "agents", params(("id" = AgentId, Path)),
    request_body = GoBack, responses((status = 200, body = Left)))]
async fn return_to(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<AgentId>,
    Body(new, command): Body<GoBack>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| Ok(Left { version: go_back(tx, caller, id, new.to, new.files)? })).await
}

/// List what the conversation was before the user went to another moment, newest first.
#[utoipa::path(get, path = "/v1/agents/{id}/versions", tag = "agents", params(("id" = AgentId, Path)),
    responses((status = 200, body = Snapshot<Vec<Version>>)))]
async fn get_versions(
    State(web): State<Web>,
    Id(id): Id<AgentId>,
) -> Result<Json<Snapshot<Vec<Version>>>, Failed> {
    web.read(move |connection| versions(connection, id)).await
}

/// Return to a version, such as to undo going back. What the conversation is now becomes a version itself.
#[utoipa::path(post, path = "/v1/agents/{id}/versions", tag = "agents", params(("id" = AgentId, Path)),
    request_body = OpenVersion, responses((status = 200, body = Left)))]
async fn change_version(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<AgentId>,
    Body(new, command): Body<OpenVersion>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| Ok(Left { version: open_version(tx, caller, id, new.version, new.files)? }))
        .await
}

/// Copy an agent into a new one with its own workspace, which goes on from the same moment.
#[utoipa::path(post, path = "/v1/agents/{id}/copy", tag = "agents", params(("id" = AgentId, Path)),
    request_body = NewCopy, responses((status = 200, body = Created<AgentId>)))]
async fn copy(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<AgentId>,
    Body(new, command): Body<NewCopy>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| Ok(Created { id: copy_agent(tx, caller, id, new)? })).await
}
