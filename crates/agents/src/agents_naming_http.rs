use axum::{Extension, Json, extract::State};
use huxflux_kernel::AgentId;
use huxflux_policy::Caller;
use huxflux_web::{Body, Failed, Id, Reply, Snapshot, Web};
use serde::Deserialize;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    agents_naming::Naming,
    agents_queries::naming,
    commands::{rename_agent::rename_agent, set_naming::set_naming},
};

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(rename)).routes(routes!(get_naming, change_naming))
}

#[derive(Debug, Deserialize, ToSchema)]
struct Rename {
    /// `null` turns automatic names on again.
    name: Option<String>,
}

/// Name an agent yourself.
#[utoipa::path(post, path = "/v1/agents/{id}/name", tag = "agents", params(("id" = AgentId, Path)),
    request_body = Rename, responses((status = 204)))]
async fn rename(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<AgentId>,
    Body(new, command): Body<Rename>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| rename_agent(tx, caller, id, new.name.as_deref())).await
}

/// Get how agents are named.
#[utoipa::path(get, path = "/v1/naming", tag = "agents", responses((status = 200, body = Snapshot<Naming>)))]
async fn get_naming(State(web): State<Web>) -> Result<Json<Snapshot<Naming>>, Failed> {
    web.read(naming).await
}

/// Choose how agents are named, such as by which model. What you leave out gets its default.
#[utoipa::path(post, path = "/v1/naming", tag = "agents", request_body = Naming,
    responses((status = 204)))]
async fn change_naming(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(new, command): Body<Naming>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| set_naming(tx, caller, new)).await
}
