use axum::{
    Extension, Json,
    extract::{Path, State},
};
use huxflux_kernel::{AgentId, EntryId, Error};
use huxflux_policy::Caller;
use huxflux_web::{Command, Failed, Id, Reply, Snapshot, Web};
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{agents_entries::Entry, agents_pins::pins, commands::pin_entry::pin_entry};

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(list)).routes(routes!(pin)).routes(routes!(unpin))
}

/// List what the user pinned in a chat, in the order of the chat. Without what is only in a version that the user left.
#[utoipa::path(get, path = "/v1/agents/{id}/pins", tag = "agents", params(("id" = AgentId, Path)),
    responses((status = 200, body = Snapshot<Vec<Entry>>)))]
async fn list(State(web): State<Web>, Id(id): Id<AgentId>) -> Result<Json<Snapshot<Vec<Entry>>>, Failed> {
    web.read(move |connection| pins(connection, id)).await
}

/// Pin an entry of a chat, on all devices. Up to 100 in one chat.
#[utoipa::path(post, path = "/v1/agents/{id}/transcript/{entry}/pin", tag = "agents",
    params(("id" = AgentId, Path), ("entry" = EntryId, Path)), responses((status = 204)))]
async fn pin(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Path(which): Path<(String, String)>,
    command: Command,
) -> Result<Reply, Failed> {
    let (id, entry) = ids(which)?;
    web.run(command, move |tx| pin_entry(tx, caller, id, entry, true)).await
}

/// Unpin an entry of a chat.
#[utoipa::path(post, path = "/v1/agents/{id}/transcript/{entry}/unpin", tag = "agents",
    params(("id" = AgentId, Path), ("entry" = EntryId, Path)), responses((status = 204)))]
async fn unpin(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Path(which): Path<(String, String)>,
    command: Command,
) -> Result<Reply, Failed> {
    let (id, entry) = ids(which)?;
    web.run(command, move |tx| pin_entry(tx, caller, id, entry, false)).await
}

pub(crate) fn ids((id, entry): (String, String)) -> Result<(AgentId, EntryId), Error> {
    let wrong = |_| Error::invalid("invalid_id", "Not an ID.");
    Ok((id.parse().map_err(wrong)?, entry.parse().map_err(wrong)?))
}
