use axum::{Extension, Json, Router, extract::State, routing::post};
use huxflux_kernel::{ClientId, Error, Result};
use huxflux_policy::Caller;
use huxflux_tunnel::PublicKey;
use huxflux_web::{Body, Command, Failed, Reply, Sender, Snapshot, Web};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    commands::{
        add_key::add_key, create_link::create_link, pair_app::pair_app, set_outside::set_outside,
        use_relay::use_relay,
    },
    remote_model::{Overview, Remote},
    remote_queries,
    remote_sign_in::{self, Started},
};

/// These need `require_client` and an `Extension` with the hub's `Remote`.
pub fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(overview))
        .routes(routes!(set_relay))
        .routes(routes!(set_web_address))
        .routes(routes!(start_sign_in))
        .routes(routes!(link))
        .routes(routes!(key))
}

/// Everything that an app without access can do from elsewhere.
pub(crate) fn pairing_routes(web: Web, remote: Remote, key: PublicKey) -> Router {
    let not_paired =
        async || Failed(Error::denied("not_paired", "Pair this app with the hub first, or pair it again."));
    Router::new()
        .route("/v1/clients/pair", post(pair))
        .fallback(not_paired)
        .layer(Extension(remote))
        .layer(Extension(key))
        .with_state(web)
}

#[derive(Debug, Deserialize, ToSchema)]
struct UseRelay {
    /// Such as `https://relay.example.com`. Without one, the hub can be reached only in its own network.
    relay: Option<String>,
}

#[derive(Debug, Deserialize, ToSchema)]
struct SetOutside {
    on: bool,
    /// Who gives out the certificates: the address of an ACME directory. Without one it stays the same, and is Let's
    /// Encrypt at first. The user accepts the issuer's terms by turning it on.
    issuer: Option<String>,
}

#[derive(Serialize, ToSchema)]
struct RelaySignIn {
    /// The user opens it in any browser.
    address: String,
    /// The page there shows the same one.
    code: String,
    expires_at_ms: i64,
}

#[derive(Serialize, ToSchema)]
struct PairingLink {
    /// Show it as a QR code. Whoever sees it can add one app.
    link: String,
    expires_at_ms: i64,
}

#[derive(Debug, Deserialize, ToSchema)]
struct AddKey {
    /// The public key that this app made for itself.
    key: PublicKey,
}

#[derive(Deserialize)]
struct PairApp {
    code: String,
    name: String,
}

#[derive(Serialize)]
struct PairedApp {
    id: ClientId,
    token: String,
}

/// Get whether the hub can be reached from anywhere, and how.
#[utoipa::path(get, path = "/v1/remote", tag = "remote", responses((status = 200, body = Snapshot<Overview>)))]
async fn overview(
    State(web): State<Web>,
    Extension(remote): Extension<Remote>,
) -> Result<Json<Snapshot<Overview>>, Failed> {
    let now = web.store.clock.now().as_millisecond();
    web.read(move |connection| remote_queries::overview(connection, &remote, now)).await
}

/// Choose the relay that makes the hub reachable from anywhere.
#[utoipa::path(post, path = "/v1/remote", tag = "remote", request_body = UseRelay,
    responses((status = 204)))]
async fn set_relay(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(UseRelay { relay }, command): Body<UseRelay>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| use_relay(tx, caller, relay.as_deref())).await
}

/// Let agent systems outside reach this hub with a key, at a web address below the domain of its relay. They reach only
/// `/mcp`, `/a2a` and the agent card. Sending it again tries at once to get a certificate.
#[utoipa::path(post, path = "/v1/remote/outside", tag = "remote", request_body = SetOutside,
    responses((status = 204)))]
async fn set_web_address(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(SetOutside { on, issuer }, command): Body<SetOutside>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| set_outside(tx, caller, on, issuer.as_deref())).await
}

/// Sign in to a relay that asks who the user is. The hub waits for the user and then connects by itself.
#[utoipa::path(post, path = "/v1/remote/sign-in", tag = "remote", responses((status = 200, body = RelaySignIn)))]
async fn start_sign_in(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(remote): Extension<Remote>,
    _: Command,
) -> Result<Json<RelaySignIn>, Failed> {
    let Started { address, code, expires_at_ms } = remote_sign_in::start(web, &remote, caller).await?;
    Ok(Json(RelaySignIn { address: address.into(), code, expires_at_ms }))
}

/// Create a link that adds an app from anywhere. It works once, for ten minutes.
#[utoipa::path(post, path = "/v1/remote/links", tag = "remote", responses((status = 200, body = PairingLink)))]
async fn link(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(remote): Extension<Remote>,
    _: Command,
) -> Result<Json<PairingLink>, Failed> {
    // Without `Web::run`, which would save the link.
    let created = web.store.write(move |tx| create_link(tx, caller, remote.identity.public()));
    let (link, expires_at_ms) = created.await?;
    Ok(Json(PairingLink { link: link.to_string(), expires_at_ms }))
}

/// Let the app that asks connect from anywhere too.
#[utoipa::path(post, path = "/v1/remote/key", tag = "remote", request_body = AddKey,
    responses((status = 204)))]
async fn key(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(Sender(sender)): Extension<Sender>,
    Body(AddKey { key }, command): Body<AddKey>,
) -> Result<Reply, Failed> {
    let client: ClientId = sender.parse().map_err(Error::internal)?;
    web.run(command, move |tx| add_key(tx, caller, client, key)).await
}

/// The same as in the hub's own network, except that it also remembers the app's key.
async fn pair(
    State(web): State<Web>,
    Extension(remote): Extension<Remote>,
    Extension(key): Extension<PublicKey>,
    Body(PairApp { code, name }, _): Body<PairApp>,
) -> Result<Json<PairedApp>, Failed> {
    let paired = web.store.write(move |tx| pair_app(tx, &code, &name, key));
    let (id, token) = remote.attempts.limit(paired).await?;
    Ok(Json(PairedApp { id, token }))
}
