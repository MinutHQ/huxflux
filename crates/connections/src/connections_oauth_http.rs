use std::{collections::BTreeMap, sync::Arc};

use axum::{
    Json, Router,
    body::Bytes,
    extract::{DefaultBodyLimit, Path, RawQuery, State},
    http::{HeaderMap, StatusCode, header::CACHE_CONTROL},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use huxflux_access::{
    ACCESS_TOKEN_MS, ConnectPage, NewConnectRequest, SCOPE, Tokens, Trade, ask_to_connect,
    can_ask_to_connect, connect_page, give_grant, origin, renew_tokens, revoke_tokens, trade_grant,
};
use huxflux_files::{Who, is_picture, save_file};
use huxflux_kernel::{Error, ErrorKind, FileHash, Result, is_protected};
use serde_json::json;
use tokio::sync::Semaphore;
use url::Url;

use crate::{
    connections_follow::Desk,
    connections_oauth_model::{self as model, About, Client, Given},
    connections_oauth_page as page,
};

/// Everything here is open to strangers.
const MOST_BYTES: usize = 16 * 1024;
const MOST_LOGO_BYTES: usize = 1024 * 1024;
/// Documents of strangers that are loaded at once.
const MOST_LOADING: usize = 2;

type Fields = BTreeMap<String, String>;

pub(crate) fn routes() -> Router<Desk> {
    Router::new()
        .route("/.well-known/oauth-authorization-server", get(server))
        .route("/.well-known/oauth-protected-resource", get(resource))
        .route("/.well-known/oauth-protected-resource/{place}", get(resource_at))
        .route("/oauth/register", post(register))
        .route("/oauth/authorize", get(authorize))
        .route("/oauth/wait/{page}", get(wait))
        .route("/oauth/token", post(token))
        .route("/oauth/revoke", post(revoke))
        .layer(DefaultBodyLimit::max(MOST_BYTES))
        .layer(DefaultBodyLimit::max(MOST_BYTES))
}

/// An error as RFC 6749 wants it.
struct Refusal(StatusCode, &'static str, &'static str);

impl IntoResponse for Refusal {
    fn into_response(self) -> Response {
        let body = Json(json!({ "error": self.1, "error_description": self.2 }));
        (self.0, [(CACHE_CONTROL, "no-store")], body).into_response()
    }
}

fn wrong(error: &'static str, why: &'static str) -> Refusal {
    Refusal(StatusCode::BAD_REQUEST, error, why)
}

impl From<Error> for Refusal {
    fn from(error: Error) -> Self {
        if error.kind() == ErrorKind::Internal {
            tracing::error!("signing in failed: {error}");
        }
        Self(StatusCode::INTERNAL_SERVER_ERROR, "server_error", "Try again later.")
    }
}

/// Where the caller came. Others could read what is sent over an address without encryption.
fn safe_origin(headers: &HeaderMap) -> Result<String, Refusal> {
    let origin = origin(headers);
    let is_safe = Url::parse(&origin).is_ok_and(|origin| is_protected(&origin));
    let why = "Signing in needs an https address. A proxy in front has to send X-Forwarded-Proto.";
    if is_safe { Ok(origin) } else { Err(Refusal(StatusCode::NOT_FOUND, "invalid_request", why)) }
}

async fn server(headers: HeaderMap) -> Result<Response, Refusal> {
    Ok(Json(model::server(&safe_origin(&headers)?)).into_response())
}

async fn resource(headers: HeaderMap) -> Result<Response, Refusal> {
    Ok(Json(model::resource(&safe_origin(&headers)?, "")).into_response())
}

async fn resource_at(Path(place): Path<String>, headers: HeaderMap) -> Result<Response, Refusal> {
    if !["mcp", "a2a"].contains(&place.as_str()) {
        return Err(Refusal(StatusCode::NOT_FOUND, "invalid_request", "There is nothing at this address."));
    }
    Ok(Json(model::resource(&safe_origin(&headers)?, &format!("/{place}"))).into_response())
}

async fn register(headers: HeaderMap, body: Bytes) -> Result<Response, Refusal> {
    safe_origin(&headers)?;
    let about: About = serde_json::from_slice(&body)
        .map_err(|_| wrong("invalid_client_metadata", "Send a JSON object as in RFC 7591."))?;
    let client = Client::register(about).ok_or_else(|| {
        wrong("invalid_redirect_uri", "Name addresses with https, or with http on the user's own computer.")
    })?;
    Ok((StatusCode::CREATED, [(CACHE_CONTROL, "no-store")], Json(client.described())).into_response())
}

async fn authorize(State(desk): State<Desk>, headers: HeaderMap, RawQuery(query): RawQuery) -> Response {
    match begin(&desk, &headers, &query.unwrap_or_default()).await {
        // So that loading the page again doesn't ask the user again.
        Ok(page) => Redirect::to(&format!("/oauth/wait/{page}")).into_response(),
        Err(why) => page::refused(why),
    }
}

/// Returns the secret of the page that waits, or what to tell the user.
async fn begin(desk: &Desk, headers: &HeaderMap, query: &str) -> Result<String, &'static str> {
    const BUSY: &str = "Too many systems ask at the moment. Try again in a few minutes.";
    let origin = safe_origin(headers).map_err(|refusal| refusal.2)?;
    let fields = model::fields(query.as_bytes()).ok_or("The other system sent a field twice.")?;
    let field = |name: &str| fields.get(name).map(String::as_str).filter(|value| !value.is_empty());
    let can_ask = desk.web.store.read(can_ask_to_connect).await.map_err(|_| "Try again later.")?;
    if !can_ask {
        return Err(BUSY);
    }
    let place = desk.loading.try_acquire().map_err(|_| BUSY)?;
    let client = find(desk, field("client_id").unwrap_or_default()).await;
    let client = client.ok_or("The hub can't find out which system this is.")?;
    let redirect = field("redirect_uri").and_then(|wanted| client.redirect(wanted));
    let redirect =
        redirect.ok_or("The other system didn't say before that it wants you back at this address.")?;
    if field("response_type") != Some("code") || field("code_challenge_method") != Some("S256") {
        return Err("The other system has to sign in with OAuth 2.1: a code, and PKCE with S256.");
    }
    let challenge =
        field("code_challenge").and_then(model::challenge).ok_or("The code challenge is wrong.")?;
    let audience =
        model::audience(field("resource"), &origin).ok_or("The other system wants another server.")?;
    let logo = match &client.logo {
        Some(logo) => desk.outbound.load(logo, MOST_LOGO_BYTES).await,
        None => None,
    };
    let logo = logo.filter(|logo| is_picture(logo));
    drop(place);
    let new = NewConnectRequest {
        client: client.id,
        address: client.address,
        name: client.name,
        picture: logo.as_ref().map(|logo| FileHash::of(logo)),
        redirect,
        state: field("state").map(Into::into),
        challenge,
        audience,
    };
    let files = desk.files.clone();
    let ask = desk.web.store.write(move |tx| {
        let (id, page) = ask_to_connect(tx, &new)?;
        if let Some(logo) = logo {
            save_file(tx, &files, &logo, Who::User, &format!("connect-request:{id}"))?;
        }
        Ok(page)
    });
    ask.await.map_err(|error| if error.kind() == ErrorKind::Limited { BUSY } else { "Try again later." })
}

/// The document at its ID says who it is. Otherwise it has registered, and nobody knows.
async fn find(desk: &Desk, id: &str) -> Option<Client> {
    let Some(address) = model::document_of(id) else { return Client::registered(id) };
    Client::of_document(&address, &desk.outbound.load(&address, MOST_BYTES).await?)
}

async fn wait(State(desk): State<Desk>, Path(secret): Path<String>) -> Result<Response, Refusal> {
    let (now_ms, page) = (desk.web.store.clock.now().as_millisecond(), secret.clone());
    let now = desk.web.store.read(move |connection| connect_page(connection, &page, now_ms)).await?;
    Ok(match now {
        ConnectPage::Waiting { request, code } => page::waiting(&request, &code),
        ConnectPage::Declined(back) => page::declined(back.as_str()),
        ConnectPage::Over => page::over(),
        ConnectPage::Allowed => match desk.web.store.write(move |tx| give_grant(tx, &secret)).await? {
            Some(back) => (page::HEADERS, Redirect::to(back.as_str())).into_response(),
            None => page::over(),
        },
    })
}

async fn token(State(desk): State<Desk>, headers: HeaderMap, body: Bytes) -> Result<Response, Refusal> {
    let origin = safe_origin(&headers)?;
    let fields = model::fields(&body).ok_or_else(|| wrong("invalid_request", "A field came twice."))?;
    let audience = match fields.get("resource") {
        Some(wanted) => Some(
            model::audience(Some(wanted), &origin)
                .ok_or_else(|| wrong("invalid_target", "This hub has nothing at this address."))?,
        ),
        None => None,
    };
    let tokens = match fields.get("grant_type").map(String::as_str) {
        Some("authorization_code") => trade(&desk, fields, audience).await?,
        Some("refresh_token") => {
            let work = move |tx: &mut huxflux_store::Tx<'_>| {
                renew_tokens(
                    tx,
                    text(&fields, "refresh_token"),
                    text(&fields, "client_id"),
                    audience.as_deref(),
                )
            };
            desk.web.store.write(work).await?
        }
        _ => return Err(wrong("unsupported_grant_type", "Use authorization_code or refresh_token.")),
    };
    let Tokens { access, refresh, .. } = tokens.ok_or_else(|| {
        wrong("invalid_grant", "It is wrong, was used already or has ended. Ask the user to connect again.")
    })?;
    let given = Given {
        access_token: access,
        token_type: "Bearer",
        expires_in: ACCESS_TOKEN_MS / 1000,
        refresh_token: refresh,
        scope: SCOPE,
    };
    Ok(([(CACHE_CONTROL, "no-store")], Json(given)).into_response())
}

fn text<'a>(fields: &'a Fields, name: &str) -> &'a str {
    fields.get(name).map(String::as_str).unwrap_or_default()
}

async fn trade(desk: &Desk, fields: Fields, audience: Option<String>) -> Result<Option<Tokens>> {
    let work = move |tx: &mut huxflux_store::Tx<'_>| {
        let trade = Trade {
            grant: text(&fields, "code"),
            client: text(&fields, "client_id"),
            redirect: fields.get("redirect_uri").map(String::as_str),
            verifier: text(&fields, "code_verifier"),
            audience: audience.as_deref(),
        };
        trade_grant(tx, trade)
    };
    desk.web.store.write(work).await
}

/// RFC 7009. A token that nobody knows is fine, because it doesn't work.
async fn revoke(State(desk): State<Desk>, headers: HeaderMap, body: Bytes) -> Result<StatusCode, Refusal> {
    safe_origin(&headers)?;
    let fields = model::fields(&body).ok_or_else(|| wrong("invalid_request", "A field came twice."))?;
    let work = move |tx: &mut huxflux_store::Tx<'_>| {
        revoke_tokens(tx, text(&fields, "token"), text(&fields, "client_id"))
    };
    desk.web.store.write(work).await?;
    Ok(StatusCode::OK)
}

/// Places for what loads the documents of strangers.
pub(crate) fn loading() -> Arc<Semaphore> {
    Arc::new(Semaphore::new(MOST_LOADING))
}
