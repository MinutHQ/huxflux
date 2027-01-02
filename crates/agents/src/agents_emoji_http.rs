use axum::{
    Extension,
    extract::{Path, State},
};
use huxflux_kernel::{AgentId, EntryId, Error};
use huxflux_policy::Caller;
use huxflux_web::{Body, Failed, Reply, Web};
use serde::Deserialize;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::commands::set_reactions::set_reactions;

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(react))
}

#[derive(Debug, Deserialize, ToSchema)]
struct MyReactions {
    /// At most ten. Empty takes all of yours away.
    emoji: Vec<String>,
}

/// Put emoji on an entry, in place of those that you put there before. What the agent put there stays.
///
/// The agent hears of it with your next message. A reaction alone never starts a turn, and never allows anything.
#[utoipa::path(put, path = "/v1/agents/{id}/transcript/{entry}/reactions", tag = "agents",
    params(("id" = AgentId, Path), ("entry" = EntryId, Path)), request_body = MyReactions,
    responses((status = 204)))]
async fn react(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Path((id, entry)): Path<(String, String)>,
    Body(new, command): Body<MyReactions>,
) -> Result<Reply, Failed> {
    let wrong = |_| Error::invalid("invalid_id", "Not an ID.");
    let (id, entry): (AgentId, EntryId) = (id.parse().map_err(wrong)?, entry.parse().map_err(wrong)?);
    web.run(command, move |tx| set_reactions(tx, caller, id, entry, &new.emoji)).await
}
