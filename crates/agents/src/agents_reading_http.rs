use axum::{Extension, extract::State};
use huxflux_kernel::{AgentId, TurnId};
use huxflux_policy::Caller;
use huxflux_web::{Body, Command, Failed, Id, Reply, Web};
use serde::Deserialize;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::commands::{dismiss_failure::dismiss_failure, mark_read::mark_read, mark_unread::mark_unread};

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(read)).routes(routes!(unread)).routes(routes!(dismiss))
}

#[derive(Debug, Deserialize, ToSchema)]
struct ReadTo {
    /// The `seq` of the newest thing that the user has seen: of an entry, of the transcript as it was loaded, or of an
    /// event about this agent since then.
    to: u64,
}

/// Mark a chat as read up to some point, on all devices.
///
/// Do this when the user opens it or something arrives while it is shown. It never goes back.
#[utoipa::path(post, path = "/v1/agents/{id}/read", tag = "agents", params(("id" = AgentId, Path)),
    request_body = ReadTo, responses((status = 204)))]
async fn read(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<AgentId>,
    Body(ReadTo { to }, command): Body<ReadTo>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| mark_read(tx, caller, id, to)).await
}

/// Mark a chat as unread again, until it is opened the next time.
#[utoipa::path(post, path = "/v1/agents/{id}/unread", tag = "agents", params(("id" = AgentId, Path)),
    responses((status = 204)))]
async fn unread(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<AgentId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| mark_unread(tx, caller, id)).await
}

/// Leave a failed turn as it is. It goes from "Needs you" on all devices, and a new failure is listed again.
#[utoipa::path(post, path = "/v1/turns/{id}/dismiss", tag = "agents", params(("id" = TurnId, Path)),
    responses((status = 204)))]
async fn dismiss(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<TurnId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| dismiss_failure(tx, caller, id)).await
}
