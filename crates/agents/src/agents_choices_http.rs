use axum::{Extension, Json, extract::State};
use huxflux_policy::Caller;
use huxflux_web::{Body, Failed, Reply, Snapshot, Web};
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{agents_choices::Choices, agents_offers::choices, commands::set_choices::set_choices};

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(get_choices, change_choices))
}

/// Get what leaders can choose for their workers in every project.
#[utoipa::path(get, path = "/v1/choices", tag = "agents", responses((status = 200, body = Snapshot<Choices>)))]
async fn get_choices(State(web): State<Web>) -> Result<Json<Snapshot<Choices>>, Failed> {
    web.read(|connection| choices(connection, None)).await
}

/// Choose which harnesses and models leaders can use, and what workers get by default. A project can differ.
#[utoipa::path(post, path = "/v1/choices", tag = "agents", request_body = Choices,
    responses((status = 204)))]
async fn change_choices(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(new, command): Body<Choices>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| set_choices(tx, caller, None, new)).await
}
