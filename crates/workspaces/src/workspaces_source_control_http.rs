use axum::{Extension, Json, extract::State};
use huxflux_policy::Caller;
use huxflux_web::{Body, Failed, Reply, Snapshot, Web};
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    commands::set_source_control::set_source_control, workspaces_queries,
    workspaces_source_control::SourceControl,
};

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(get_source_control, change_source_control))
}

/// Get how new work starts and how work is updated, in every repository.
#[utoipa::path(get, path = "/v1/source-control", tag = "workspaces",
    responses((status = 200, body = Snapshot<SourceControl>)))]
async fn get_source_control(State(web): State<Web>) -> Result<Json<Snapshot<SourceControl>>, Failed> {
    web.read(workspaces_queries::source_control).await
}

/// Choose how new work starts and how work is updated. What you leave out gets its default.
#[utoipa::path(post, path = "/v1/source-control", tag = "workspaces", request_body = SourceControl,
    responses((status = 204)))]
async fn change_source_control(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(new, command): Body<SourceControl>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| set_source_control(tx, caller, new)).await
}
