use axum::{Extension, Json, extract::State};
use huxflux_policy::Caller;
use huxflux_web::{Body, Failed, Reply, Snapshot, Web};
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    agents_defaults::{NewChats, new_chats},
    commands::set_new_chats::set_new_chats,
};

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(get_defaults, change_defaults))
}

/// Get the coding agent and settings that new chats start with. Show them as chosen where the user starts a chat.
#[utoipa::path(get, path = "/v1/new-chats", tag = "agents", responses((status = 200, body = Snapshot<NewChats>)))]
async fn get_defaults(State(web): State<Web>) -> Result<Json<Snapshot<NewChats>>, Failed> {
    web.read(new_chats).await
}

/// Choose what new chats start with. What you leave out is removed. Accounts are in `/v1/default-accounts`.
///
/// A chat that is started without a `harness` gets all of it. One that names a harness gets only what it names.
#[utoipa::path(put, path = "/v1/new-chats", tag = "agents", request_body = NewChats,
    responses((status = 204)))]
async fn change_defaults(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(new, command): Body<NewChats>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| set_new_chats(tx, caller, new)).await
}
