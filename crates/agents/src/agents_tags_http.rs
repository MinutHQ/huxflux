use axum::{Extension, extract::State};
use huxflux_kernel::{AgentId, EntryId};
use huxflux_policy::Caller;
use huxflux_web::{Body, Command, Failed, Id, Reply, Web};
use serde::Deserialize;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::commands::{answer_talk::answer_talk, dismiss_mention::dismiss_mention};

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(talk)).routes(routes!(dismiss))
}

#[derive(Debug, Deserialize, ToSchema)]
struct TalkAnswer {
    /// Otherwise the message that waits is dropped, and the next one waits again.
    go_on: bool,
}

/// Let a bot and a worker go on, or stop them.
///
/// After ten messages without the user or finished work, the next one waits. A message of the user lets them go on too.
#[utoipa::path(post, path = "/v1/agents/{id}/talk", tag = "agents", params(("id" = AgentId, Path)),
    request_body = TalkAnswer, responses((status = 204)))]
async fn talk(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<AgentId>,
    Body(TalkAnswer { go_on }, command): Body<TalkAnswer>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| answer_talk(tx, caller, id, go_on)).await
}

/// Leave a message that tags you without an answer. It goes from "Needs you" on all devices.
#[utoipa::path(post, path = "/v1/mentions/{id}/dismiss", tag = "agents", params(("id" = EntryId, Path)),
    responses((status = 204)))]
async fn dismiss(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<EntryId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| dismiss_mention(tx, caller, id)).await
}
