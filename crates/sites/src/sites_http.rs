use axum::{Extension, Json, extract::State};
use huxflux_kernel::AgentId;
use huxflux_policy::Caller;
use huxflux_web::{Command, Failed, Id, Query, Reply, Snapshot, Web};
use serde::Deserialize;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    commands::forget_site::forget_site, sites_chrome, sites_model::AllowedSite, sites_queries::allowed_sites,
};

/// These need `require_client`, and an `Extension` with the hub's `Live`.
pub fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(list, forget)).merge(sites_chrome::routes())
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct Which {
    /// Exactly as in the list, such as `https://example.com`.
    site: String,
}

/// List the sites where an agent may act as you, in your Chrome. Load it again after `site.allowed` and
/// `site.forgotten` events.
#[utoipa::path(get, path = "/v1/agents/{id}/sites", tag = "chrome", params(("id" = AgentId, Path)),
    responses((status = 200, body = Snapshot<Vec<AllowedSite>>)))]
async fn list(
    State(web): State<Web>,
    Id(agent): Id<AgentId>,
) -> Result<Json<Snapshot<Vec<AllowedSite>>>, Failed> {
    web.read(move |connection| allowed_sites(connection, agent)).await
}

/// Take a site back. It counts from the agent's next command in the browser on.
#[utoipa::path(delete, path = "/v1/agents/{id}/sites", tag = "chrome", params(("id" = AgentId, Path), Which),
    responses((status = 204)))]
async fn forget(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(agent): Id<AgentId>,
    Query(Which { site }): Query<Which>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| forget_site(tx, caller, agent, &site)).await
}
