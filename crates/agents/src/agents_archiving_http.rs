use axum::{Extension, Json, extract::State};
use huxflux_policy::Caller;
use huxflux_web::{Body, Failed, Reply, Snapshot, Web};
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    agents_archiving::{Archiving, ArchivingChange, archiving},
    commands::set_archiving::{change_archiving as change, set_archiving},
};

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(get_archiving, replace_archiving, change_archiving))
}

/// Get what the hub does by itself when a chat is done.
#[utoipa::path(get, path = "/v1/archiving", tag = "agents", responses((status = 200, body = Snapshot<Archiving>)))]
async fn get_archiving(State(web): State<Web>) -> Result<Json<Snapshot<Archiving>>, Failed> {
    web.read(archiving).await
}

/// Choose all that the hub does by itself when a chat is done. What you leave out is turned off.
#[utoipa::path(put, path = "/v1/archiving", tag = "agents", request_body = Archiving, responses((status = 204)))]
async fn replace_archiving(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(new, command): Body<Archiving>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| set_archiving(tx, caller, new)).await
}

/// Change a part of what the hub does by itself when a chat is done. What you leave out stays as it is, also if another
/// app changes it at the same moment.
#[utoipa::path(patch, path = "/v1/archiving", tag = "agents", request_body = ArchivingChange,
    responses((status = 204)))]
async fn change_archiving(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(new, command): Body<ArchivingChange>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| change(tx, caller, new)).await
}
