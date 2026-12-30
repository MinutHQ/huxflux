use axum::{Extension, Json, extract::State};
use huxflux_decisions::Deciders;
use huxflux_kernel::ProjectId;
use huxflux_policy::Caller;
use huxflux_web::{Body, Failed, Web};
use serde::Deserialize;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::placement_flow::{Asked, Placed, place};

/// These need an `Extension` with the hub's `Deciders`.
pub fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(choose))
}

#[derive(Debug, Deserialize, ToSchema)]
struct Looking {
    /// What the worker will be asked.
    text: String,
    project: Option<ProjectId>,
}

/// Find the repository that a message belongs in, before starting a worker with it. Starts nothing.
#[utoipa::path(post, path = "/v1/repository-choices", tag = "tasks", request_body = Looking,
    responses((status = 200, body = Placed)))]
async fn choose(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(deciders): Extension<Deciders>,
    Body(Looking { text, project }, _): Body<Looking>,
) -> Result<Json<Placed>, Failed> {
    caller.require_user()?;
    Ok(Json(place(&web.store, &deciders, Asked { text, project, is_from_outside: false }, true).await?))
}
