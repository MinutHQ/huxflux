use axum::{Json, extract::State};
use huxflux_kernel::{AgentId, ProjectId, TurnId};
use huxflux_web::{Failed, Id, Query, Snapshot, Web};
use serde::Deserialize;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    usage_limits::AccountLimits,
    usage_model::{AgentUsage, Period, ProjectUsage, TurnUsage},
    usage_queries,
    usage_recent::RecentUsage,
};

const MOST_TURNS: u32 = 200;

/// These need `require_client`.
pub fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(get_period))
        .routes(routes!(get_recent))
        .routes(routes!(get_limits))
        .routes(routes!(get_agent))
        .routes(routes!(get_turns))
        .routes(routes!(get_project))
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct Which {
    /// Today and the days before it, at most 366.
    #[param(default = 30)]
    days: Option<u16>,
    /// That of the user, such as `Europe/Stockholm`. It decides when a day begins. By default, that is UTC.
    time_zone: Option<String>,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct Page {
    /// The oldest turn you have. Without it, the newest turns are returned.
    #[param(value_type = Option<String>)]
    before: Option<TurnId>,
    /// At most 200.
    #[param(default = 50)]
    limit: Option<u32>,
}

/// Get what all agents used, by day and by account.
///
/// An account is what a harness is signed in to on a machine. Only work that went through this hub is counted.
#[utoipa::path(get, path = "/v1/usage", tag = "usage", params(Which),
    responses((status = 200, body = Snapshot<Period>)))]
async fn get_period(
    State(web): State<Web>,
    Query(Which { days, time_zone }): Query<Which>,
) -> Result<Json<Snapshot<Period>>, Failed> {
    let now = web.store.clock.now();
    web.read(move |connection| {
        usage_queries::period(connection, days.unwrap_or(30), time_zone.as_deref(), now)
    })
    .await
}

/// Get what all agents used in the last 24 hours, 7 days and 30 days, by harness and by account.
///
/// Only work that went through this hub is counted. Load it again after `agent.tokens_used` and `usage.cost_added`.
#[utoipa::path(get, path = "/v1/usage/recent", tag = "usage",
    responses((status = 200, body = Snapshot<RecentUsage>)))]
async fn get_recent(State(web): State<Web>) -> Result<Json<Snapshot<RecentUsage>>, Failed> {
    let now = web.store.clock.now();
    web.read(move |connection| usage_queries::recent_usage(connection, now)).await
}

/// List the usage limits of accounts, as far as their harnesses say anything about them.
///
/// Load it again after `usage.limits_changed` and `agent.limit_changed` events.
#[utoipa::path(get, path = "/v1/usage/limits", tag = "usage",
    responses((status = 200, body = Snapshot<Vec<AccountLimits>>)))]
async fn get_limits(State(web): State<Web>) -> Result<Json<Snapshot<Vec<AccountLimits>>>, Failed> {
    let now = web.store.clock.now();
    web.read(move |connection| usage_queries::usage_limits(connection, now)).await
}

/// Get what an agent has used, and how full its memory is.
///
/// Load it again after `agent.tokens_used`, `usage.cost_added` and `agent.context_changed` events.
#[utoipa::path(get, path = "/v1/agents/{id}/usage", tag = "usage", params(("id" = AgentId, Path)),
    responses((status = 200, body = Snapshot<AgentUsage>)))]
async fn get_agent(
    State(web): State<Web>,
    Id(id): Id<AgentId>,
) -> Result<Json<Snapshot<AgentUsage>>, Failed> {
    web.read(move |connection| usage_queries::of_agent(connection, id)).await
}

/// Get what each turn of an agent used, newest first.
#[utoipa::path(get, path = "/v1/agents/{id}/usage/turns", tag = "usage",
    params(("id" = AgentId, Path), Page), responses((status = 200, body = Snapshot<Vec<TurnUsage>>)))]
async fn get_turns(
    State(web): State<Web>,
    Id(id): Id<AgentId>,
    Query(page): Query<Page>,
) -> Result<Json<Snapshot<Vec<TurnUsage>>>, Failed> {
    let most = page.limit.unwrap_or(50).min(MOST_TURNS);
    web.read(move |connection| usage_queries::of_turns(connection, id, page.before, most)).await
}

/// Get what a project has used, and the part of its leader and each worker.
#[utoipa::path(get, path = "/v1/projects/{id}/usage", tag = "usage", params(("id" = ProjectId, Path)),
    responses((status = 200, body = Snapshot<ProjectUsage>)))]
async fn get_project(
    State(web): State<Web>,
    Id(id): Id<ProjectId>,
) -> Result<Json<Snapshot<ProjectUsage>>, Failed> {
    web.read(move |connection| usage_queries::of_project(connection, id)).await
}
