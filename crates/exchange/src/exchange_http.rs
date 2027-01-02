//! Other servers, for the user's apps.

use axum::{
    Extension, Json,
    extract::{Request, State},
    http::StatusCode,
    middleware::Next,
    response::Response,
};
use huxflux_commonartifacts::{ArtifactInfo, Page, Space};
use huxflux_kernel::{ApiKey, ArtifactId, Error, Result, ServerId};
use huxflux_policy::Caller;
use huxflux_web::{Body, Command, Created, Failed, Id, Query, Reply, Snapshot, Web};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    commands::disconnect_server::disconnect_server,
    exchange_model::{AtHome, NewHome, Server},
    exchange_page_http,
    exchange_remote::{Extra, For},
    exchange_servers::Exchange,
    exchange_store as store, exchange_there_http,
};

/// They need `require_client`, and an `Extension` with the `Exchange`.
pub fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(servers, connect))
        .routes(routes!(start_sign_in))
        .routes(routes!(finish_sign_in))
        .routes(routes!(disconnect))
        .routes(routes!(spaces))
        .routes(routes!(there, open))
        .routes(routes!(home, push))
        .routes(routes!(get_newest))
        .merge(exchange_there_http::routes())
        .merge(exchange_page_http::routes())
}

/// List the servers that the user connected.
#[utoipa::path(get, path = "/v1/artifact-servers", tag = "artifact servers",
    responses((status = 200, body = Snapshot<Vec<Server>>)))]
async fn servers(State(web): State<Web>) -> Result<Json<Snapshot<Vec<Server>>>, Failed> {
    web.read(store::servers).await
}

#[derive(Deserialize, ToSchema)]
struct NewServer {
    /// Such as `agents.acme.com`.
    url: String,
    /// From that server's own settings. It is kept encrypted and never shown again.
    token: ApiKey,
}

/// Connect a server with a token that the user made there. For one that is connected already, this only changes the
/// token. Then show `person_name`, so that nobody connects the wrong account unnoticed.
#[utoipa::path(post, path = "/v1/artifact-servers", tag = "artifact servers", request_body = NewServer,
    responses((status = 200, body = Created<ServerId>)))]
async fn connect(
    Extension(exchange): Extension<Exchange>,
    Extension(caller): Extension<Caller>,
    Body(NewServer { url, token }, _): Body<NewServer>,
) -> Result<Json<Created<ServerId>>, Failed> {
    caller.require_user()?;
    let id = exchange.connect(&url, token.reveal().to_owned()).await.map_err(Error::from)?;
    Ok(Json(Created { id }))
}

#[derive(Deserialize, ToSchema)]
struct NewSignIn {
    url: String,
    /// `http://127.0.0.1:{port}/artifact-servers`, where the app listens on the computer of the user.
    redirect_uri: String,
}

#[derive(Serialize, ToSchema)]
struct SignIn {
    /// Open it in the user's browser.
    address: String,
}

/// Start to sign in to a server. If the code is `token_needed`, the server only takes a token.
#[utoipa::path(post, path = "/v1/artifact-servers/sign-in", tag = "artifact servers", request_body = NewSignIn,
    responses((status = 200, body = SignIn)))]
async fn start_sign_in(
    Extension(exchange): Extension<Exchange>,
    Extension(caller): Extension<Caller>,
    Body(NewSignIn { url, redirect_uri }, _): Body<NewSignIn>,
) -> Result<Json<SignIn>, Failed> {
    caller.require_user()?;
    Ok(Json(SignIn { address: exchange.start_sign_in(&url, redirect_uri).await.map_err(Error::from)? }))
}

#[derive(Deserialize, ToSchema)]
struct SignedIn {
    /// The whole address that the browser came back to.
    address: String,
}

/// Finish signing in, with what the browser brought back. It works once, for ten minutes.
#[utoipa::path(post, path = "/v1/artifact-servers/sign-in/finish", tag = "artifact servers",
    request_body = SignedIn, responses((status = 200, body = Created<ServerId>)))]
async fn finish_sign_in(
    Extension(exchange): Extension<Exchange>,
    Extension(caller): Extension<Caller>,
    Body(SignedIn { address }, _): Body<SignedIn>,
) -> Result<Json<Created<ServerId>>, Failed> {
    caller.require_user()?;
    Ok(Json(Created { id: exchange.finish_sign_in(&address).await.map_err(Error::from)? }))
}

/// Disconnect a server. What came from there is deleted here, and what was made here stays in both places.
#[utoipa::path(delete, path = "/v1/artifact-servers/{id}", tag = "artifact servers",
    params(("id" = ServerId, Path)), responses((status = 204)))]
async fn disconnect(
    State(web): State<Web>,
    Extension(exchange): Extension<Exchange>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<ServerId>,
    command: Command,
) -> Result<Reply, Failed> {
    let ending = exchange.ending(id).await;
    let done = web.run(command, move |tx| disconnect_server(tx, caller, id)).await?;
    if let Some(ending) = ending {
        web.tasks.spawn(ending);
    }
    Ok(done)
}

/// List where the user can push something new.
#[utoipa::path(get, path = "/v1/artifact-servers/{id}/spaces", tag = "artifact servers",
    params(("id" = ServerId, Path)), responses((status = 200, body = Vec<Space>)))]
async fn spaces(
    Extension(exchange): Extension<Exchange>,
    Id(id): Id<ServerId>,
) -> Result<Json<Vec<Space>>, Failed> {
    Ok(Json(exchange.spaces(id, &For::Person).await.map_err(Error::from)?))
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
struct Listing {
    space: Option<String>,
    /// `next` from the answer before.
    cursor: Option<String>,
}

/// List what the user can see on a server, the most recently changed first.
#[utoipa::path(get, path = "/v1/artifact-servers/{id}/artifacts", tag = "artifact servers",
    params(("id" = ServerId, Path), Listing), responses((status = 200, body = Page<ArtifactInfo>)))]
async fn there(
    Extension(exchange): Extension<Exchange>,
    Id(id): Id<ServerId>,
    Query(Listing { space, cursor }): Query<Listing>,
) -> Result<Json<Page<ArtifactInfo>>, Failed> {
    let mut query = Vec::new();
    query.extend(space.map(|space| ("space", space)));
    query.extend(cursor.map(|cursor| ("cursor", cursor)));
    let extra = Extra { query, ..Extra::default() };
    let (_, remote) = exchange.remote(id).await.map_err(Error::from)?;
    let found = remote.send(Method::GET, &["artifacts"], &For::Person, None::<&()>, extra).await;
    Ok(Json(found.map_err(Error::from)?))
}

#[derive(Debug, Deserialize, ToSchema)]
#[schema(as = WantedArtifact)]
struct Wanted {
    /// Its ID there.
    id: String,
}

/// Get an artifact from a server, to show it like one of this hub. The same one gives the same ID each time.
#[utoipa::path(post, path = "/v1/artifact-servers/{id}/artifacts", tag = "artifact servers",
    params(("id" = ServerId, Path)), request_body = Wanted,
    responses((status = 200, body = Created<ArtifactId>)))]
async fn open(
    Extension(exchange): Extension<Exchange>,
    Id(server): Id<ServerId>,
    Body(Wanted { id }, _): Body<Wanted>,
) -> Result<Json<Created<ArtifactId>>, Failed> {
    let id = exchange.open(server, &id).await.map_err(Error::from)?;
    Ok(Json(Created { id }))
}

/// Read how an artifact is at its home now. A newer version from there is then here too.
#[utoipa::path(get, path = "/v1/artifacts/{id}/home", tag = "artifact servers",
    params(("id" = ArtifactId, Path)), responses((status = 200, body = AtHome)))]
async fn home(
    Extension(exchange): Extension<Exchange>,
    Id(id): Id<ArtifactId>,
) -> Result<Json<AtHome>, Failed> {
    Ok(Json(exchange.look(id).await.map_err(Error::from)?))
}

#[derive(Debug, Deserialize, ToSchema)]
struct Destination {
    /// Only for one that has no home on another server yet. Otherwise its next version goes to its home.
    to: Option<NewHome>,
}

/// Send the newest version to another server. Asking again after no answer never makes two.
///
/// If someone was faster there, the code is `conflict`. Then get their version, or push a copy as a new artifact.
#[utoipa::path(post, path = "/v1/artifacts/{id}/home", tag = "artifact servers",
    params(("id" = ArtifactId, Path)), request_body = Destination, responses((status = 204)))]
async fn push(
    State(web): State<Web>,
    Extension(exchange): Extension<Exchange>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<ArtifactId>,
    Body(Destination { to }, _): Body<Destination>,
) -> Result<StatusCode, Failed> {
    caller.require_user()?;
    // It goes on when the app disconnects.
    let pushing = web.tasks.spawn(async move { exchange.push_newest(caller, id, to).await });
    pushing.await.map_err(Error::internal)?.map_err(Error::from)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Take the version from its home after a conflict. The ones made here stay in the history.
#[utoipa::path(post, path = "/v1/artifacts/{id}/home/newest", tag = "artifact servers",
    params(("id" = ArtifactId, Path)), responses((status = 204)))]
async fn get_newest(
    Extension(exchange): Extension<Exchange>,
    Id(id): Id<ArtifactId>,
) -> Result<StatusCode, Failed> {
    exchange.get_newest(id).await.map_err(Error::from)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Around the routes of `artifacts`: before the user sees an artifact, its home is asked whether they still may.
pub async fn ask_home_first(
    Extension(exchange): Extension<Exchange>,
    request: Request,
    next: Next,
) -> Result<Response, Failed> {
    let path = request.uri().path().strip_prefix("/v1/artifacts/");
    let id = path.and_then(|path| path.split('/').next()).and_then(|id| id.parse().ok());
    if let Some(id) = id
        && request.method() != Method::DELETE
    {
        exchange.before_showing(id).await?;
    }
    Ok(next.run(request).await)
}
