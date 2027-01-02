use axum::{Extension, extract::State};
use huxflux_kernel::{AgentId, MachineId, RepositoryId};
use huxflux_policy::Caller;
use huxflux_web::{Body, Failed, Id, Reply, Web};
use serde::Deserialize;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::commands::{change_repository::change_repository, continue_elsewhere::continue_elsewhere};

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(move_to_repository)).routes(routes!(continue_on))
}

#[derive(Debug, Deserialize, ToSchema)]
struct MoveToRepository {
    repository: RepositoryId,
}

#[derive(Debug, Deserialize, ToSchema)]
struct ContinueOn {
    machine: MachineId,
}

/// Move an agent that started in the wrong repository. Refused if it has changes there already.
#[utoipa::path(post, path = "/v1/agents/{id}/repository", tag = "agents", params(("id" = AgentId, Path)),
    request_body = MoveToRepository, responses((status = 204)))]
async fn move_to_repository(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<AgentId>,
    Body(to, command): Body<MoveToRepository>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| change_repository(tx, caller, id, to.repository)).await
}

/// Let an agent go on whose machine, sandbox or workspace is gone, on any machine that can get its repository.
/// It has its conversation and the saved work, or else what was sent to its branch. Others keep theirs.
#[utoipa::path(post, path = "/v1/agents/{id}/continue", tag = "agents", params(("id" = AgentId, Path)),
    request_body = ContinueOn, responses((status = 204)))]
async fn continue_on(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<AgentId>,
    Body(on, command): Body<ContinueOn>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| continue_elsewhere(tx, caller, id, on.machine)).await
}
