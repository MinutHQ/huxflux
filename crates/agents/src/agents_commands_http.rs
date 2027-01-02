use axum::{Extension, Json, extract::State};
use huxflux_kernel::{AgentId, MachineId, RepositoryId};
use huxflux_policy::Caller;
use huxflux_web::{Failed, Id, Query, Snapshot, Web};
use serde::Deserialize;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    agents_commands::{Commands, commands, expected},
    agents_commands_store::Place,
};

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(of_agent)).routes(routes!(before_it_starts))
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct ForPlace {
    harness: String,
    machine: MachineId,
    /// Without one, for an agent in an empty folder.
    repository: Option<RepositoryId>,
}

/// The commands and skills that a message to this agent can start with, such as `/review`.
///
/// They belong to its harness. Load them again after `agent.commands_changed` and `agent.harness_changed`.
#[utoipa::path(get, path = "/v1/agents/{id}/commands", tag = "agents", params(("id" = AgentId, Path)),
    responses((status = 200, body = Snapshot<Commands>)))]
async fn of_agent(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<AgentId>,
) -> Result<Json<Snapshot<Commands>>, Failed> {
    caller.require_user()?;
    web.read(move |connection| commands(connection, id)).await
}

/// The commands that a new agent would probably have.
///
/// This is what the last agent like it listed, so it can be old or empty. Nothing is started to find out.
#[utoipa::path(get, path = "/v1/commands", tag = "agents", params(ForPlace),
    responses((status = 200, body = Snapshot<Commands>)))]
async fn before_it_starts(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Query(ForPlace { harness, machine, repository }): Query<ForPlace>,
) -> Result<Json<Snapshot<Commands>>, Failed> {
    caller.require_user()?;
    web.read(move |connection| expected(connection, Place { machine, harness: &harness, repository })).await
}
