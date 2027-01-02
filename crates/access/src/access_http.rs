use std::sync::Arc;

use axum::{
    Extension, Json,
    extract::{Request, State},
    http::{HeaderMap, header::AUTHORIZATION},
    middleware::Next,
    response::Response,
};
use huxflux_kernel::{ClientId, Error, ErrorKind, Result};
use huxflux_policy::Caller;
use huxflux_web::{Body, Command, Failed, Id, Reply, Sender, Snapshot, Web};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    access_artifact_keys_http,
    access_attempts::Attempts,
    access_connect_http,
    access_connections_http::{self, KeepPicture},
    access_model::{Client, Device, PairingCode},
    access_mutes_http, access_queries,
    commands::{
        create_pairing_code::create_pairing_code, pair_client::pair_client, remove_client::remove_client,
    },
};

/// The token in `Authorization: Bearer …`.
pub fn bearer(headers: &HeaderMap) -> Result<&str> {
    let token = headers.get(AUTHORIZATION).and_then(|value| value.to_str().ok()?.strip_prefix("Bearer "));
    token.ok_or_else(|| {
        let text = "Send a token in the header \"Authorization: Bearer …\".";
        Error::new(ErrorKind::Unauthenticated, "token_missing", text)
    })
}

/// Lets a request through only with a client's token, and tells the endpoint who is calling.
pub async fn require_client(
    State(web): State<Web>,
    mut request: Request,
    next: Next,
) -> Result<Response, Failed> {
    let token = bearer(request.headers())?.to_owned();
    let client =
        web.store.read(move |connection| access_queries::authenticate_client(connection, &token)).await?;
    request.extensions_mut().insert(Caller::User);
    request.extensions_mut().insert(Sender(client.id.to_string()));
    Ok(next.run(request).await)
}

/// These need `require_client`. `keep_picture` checks the picture of a connection and keeps it, because files belong to
/// a feature that needs this one.
pub fn routes(keep_picture: KeepPicture) -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(create_code))
        .routes(routes!(list))
        .routes(routes!(remove))
        .merge(access_connections_http::routes(keep_picture))
        .merge(access_connect_http::routes(keep_picture))
        .merge(access_mutes_http::routes())
        .merge(access_artifact_keys_http::routes())
}

/// These need an `Extension` with the hub's `Attempts`.
pub fn open_routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(pair))
}

#[derive(Debug, Deserialize, ToSchema)]
struct NewCode {
    device: Device,
}

#[derive(Debug, Deserialize, ToSchema)]
struct PairClient {
    code: String,
    name: String,
}

#[derive(Debug, Serialize, ToSchema)]
struct PairedClient {
    id: ClientId,
    /// Shown only this once.
    token: String,
}

/// Create a code that adds a machine or a client. It works once, for ten minutes.
#[utoipa::path(post, path = "/v1/pairing-codes", tag = "access", request_body = NewCode,
    responses((status = 200, body = PairingCode)))]
async fn create_code(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(new, _): Body<NewCode>,
) -> Result<Json<PairingCode>, Failed> {
    // Without `Web::run`, which would save the code itself.
    Ok(Json(web.store.write(move |tx| create_pairing_code(tx, caller, new.device)).await?))
}

/// Get a token for a new client with a pairing code.
#[utoipa::path(post, path = "/v1/clients/pair", tag = "access", security(()), request_body = PairClient,
    responses((status = 200, body = PairedClient)))]
async fn pair(
    State(web): State<Web>,
    Extension(attempts): Extension<Arc<Attempts>>,
    Body(PairClient { code, name }, _): Body<PairClient>,
) -> Result<Json<PairedClient>, Failed> {
    let (id, token) = attempts.limit(web.store.write(move |tx| pair_client(tx, &code, &name))).await?;
    Ok(Json(PairedClient { id, token }))
}

/// List the apps and scripts that can use the hub.
#[utoipa::path(get, path = "/v1/clients", tag = "access",
    responses((status = 200, body = Snapshot<Vec<Client>>)))]
async fn list(State(web): State<Web>) -> Result<Json<Snapshot<Vec<Client>>>, Failed> {
    web.read(access_queries::clients).await
}

/// Take back a client's access.
#[utoipa::path(delete, path = "/v1/clients/{id}", tag = "access", params(("id" = ClientId, Path)),
    responses((status = 204)))]
async fn remove(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<ClientId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| remove_client(tx, caller, id)).await
}
