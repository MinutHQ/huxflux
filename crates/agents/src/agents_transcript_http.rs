//! What a chat shows: what was said and done, and the turns that this belongs to.

use axum::{Json, extract::State};
use huxflux_kernel::{AgentId, TurnId};
use huxflux_web::{Failed, Id, Query, Snapshot, Web};
use serde::Deserialize;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    agents_model::{ChatTurn, Entry},
    agents_queries,
};

const MAX_PAGE: u32 = 200;

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(get_transcript)).routes(routes!(get_turns))
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct Page {
    /// The `position` of the oldest entry you have. Without it, the newest entries are returned.
    before: Option<u64>,
    /// At most 200.
    #[param(default = 50)]
    limit: Option<u32>,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct TurnPage {
    /// The oldest turn you have. Without it, the newest turns are returned.
    #[param(value_type = Option<String>)]
    before: Option<TurnId>,
    /// At most 200.
    #[param(default = 50)]
    limit: Option<u32>,
}

/// Get what was said and done, newest first.
///
/// A turn that failed has no entry for that. The turns say how each ended.
#[utoipa::path(get, path = "/v1/agents/{id}/transcript", tag = "agents",
    params(("id" = AgentId, Path), Page), responses((status = 200, body = Snapshot<Vec<Entry>>)))]
async fn get_transcript(
    State(web): State<Web>,
    Id(id): Id<AgentId>,
    Query(page): Query<Page>,
) -> Result<Json<Snapshot<Vec<Entry>>>, Failed> {
    let limit = page.limit.unwrap_or(50).min(MAX_PAGE);
    web.read(move |connection| {
        agents_queries::agent(connection, id)?;
        agents_queries::transcript(connection, id, page.before, limit)
    })
    .await
}

/// Get the turns of an agent, newest first: when each began and ended, and why it failed.
///
/// Each entry of the transcript names its turn. A `turn.changed` event has everything that changed in one.
#[utoipa::path(get, path = "/v1/agents/{id}/turns", tag = "agents",
    params(("id" = AgentId, Path), TurnPage), responses((status = 200, body = Snapshot<Vec<ChatTurn>>)))]
async fn get_turns(
    State(web): State<Web>,
    Id(id): Id<AgentId>,
    Query(page): Query<TurnPage>,
) -> Result<Json<Snapshot<Vec<ChatTurn>>>, Failed> {
    let limit = page.limit.unwrap_or(50).min(MAX_PAGE);
    web.read(move |connection| {
        agents_queries::agent(connection, id)?;
        agents_queries::turns(connection, id, page.before, limit)
    })
    .await
}
