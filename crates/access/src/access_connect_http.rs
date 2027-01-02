use axum::{Extension, Json, extract::State};
use huxflux_kernel::{ConnectRequestId, ConnectionId, FileHash, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;
use huxflux_web::{Body, Command, Created, Failed, Id, Reply, Snapshot, Web};
use serde::Deserialize;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    access_connect_model::ConnectRequest,
    access_connect_queries::connect_requests,
    access_connections_http::{KeepPicture, keep},
    access_connections_model::Rights,
    commands::{allow_connect::allow_connect, decline_connect::decline_connect},
};

pub(crate) fn routes(keep_picture: KeepPicture) -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(list))
        .routes(routes!(allow))
        .routes(routes!(decline))
        .layer(Extension(keep_picture))
}

/// The connection that the system gets. Tell the user that whoever can use this agent in its own system can do here
/// what these rights allow.
#[derive(Debug, Deserialize, ToSchema)]
struct AllowConnect {
    /// The user reads this on the page in their browser. Without that page, they should decline.
    code: String,
    name: String,
    /// What came with the request, or another one as for `/v1/connections`.
    picture: Option<FileHash>,
    rights: Rights,
}

/// List the systems that ask whether they may connect.
#[utoipa::path(get, path = "/v1/connect-requests", tag = "connections",
    responses((status = 200, body = Snapshot<Vec<ConnectRequest>>)))]
async fn list(State(web): State<Web>) -> Result<Json<Snapshot<Vec<ConnectRequest>>>, Failed> {
    web.read(connect_requests).await
}

/// Let a system connect, with these rights.
#[utoipa::path(post, path = "/v1/connect-requests/{id}/allow", tag = "connections",
    params(("id" = ConnectRequestId, Path)), request_body = AllowConnect,
    responses((status = 200, body = Created<ConnectionId>)))]
async fn allow(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(keep_picture): Extension<KeepPicture>,
    Id(id): Id<ConnectRequestId>,
    Body(AllowConnect { code, name, picture, rights }, command): Body<AllowConnect>,
) -> Result<Reply, Failed> {
    let allow = move |tx: &mut Tx<'_>| {
        let connection = allow_connect(tx, caller, id, &code, (&name, picture, rights))?;
        keep(tx, keep_picture, connection, picture)?;
        Ok(Created { id: connection })
    };
    web.run(command, allow).await
}

/// Refuse a system that asks whether it may connect.
#[utoipa::path(post, path = "/v1/connect-requests/{id}/decline", tag = "connections",
    params(("id" = ConnectRequestId, Path)), responses((status = 204)))]
async fn decline(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<ConnectRequestId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| decline_connect(tx, caller, id)).await
}
