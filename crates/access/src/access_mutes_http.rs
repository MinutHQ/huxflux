use axum::{Extension, extract::State};
use huxflux_kernel::{AgentId, ConnectionId};
use huxflux_policy::Caller;
use huxflux_web::{Body, Failed, Id, Reply, Web};
use serde::Deserialize;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::commands::mute_connection::mute_connection;

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(mute))
}

#[derive(Debug, Deserialize, ToSchema)]
struct Mute {
    /// Only in this chat. Without one, everywhere.
    chat: Option<AgentId>,
    muted: bool,
}

/// Mute an outside agent, or let it write again.
///
/// A muted one can't write. Work that it started goes on.
#[utoipa::path(put, path = "/v1/connections/{id}/mute", tag = "connections",
    params(("id" = ConnectionId, Path)), request_body = Mute, responses((status = 204)))]
async fn mute(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<ConnectionId>,
    Body(Mute { chat, muted }, command): Body<Mute>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| mute_connection(tx, caller, id, chat, muted)).await
}
