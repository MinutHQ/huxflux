use std::{future::pending, io, time::Duration};

use axum::{
    Json, Router,
    body::Bytes,
    extract::{
        Path, State,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    http::{HeaderMap, StatusCode, header::AUTHORIZATION},
    response::{IntoResponse, Response},
    routing::get,
    serve::ListenerExt,
};
use huxflux_kernel::{Error, ErrorKind};
use serde_json::json;
use tokio::{
    net::TcpListener,
    select,
    time::{interval, timeout},
};
use tokio_util::sync::CancellationToken;

use crate::{
    relay_guests::Guest,
    relay_hubs::{Registration, Relay, Waiting},
    relay_last_words::LastWords,
    relay_passes::{About, LONGEST, Said},
    relay_pipe::{LARGEST, PING, SILENCE, pipe},
    relay_sign_in_http,
};

/// How long a hub gets to open its half.
pub(crate) const PATIENCE: Duration = Duration::from_secs(10);
/// A hub's access token. Its `Authorization` already shows which hub it is.
const ACCESS: &str = "huxflux-access";

pub fn routes(relay: Relay) -> Router {
    let sign_in = relay.sign_in().cloned().map(relay_sign_in_http::routes).unwrap_or_default();
    Router::new()
        .route("/health", get(async || Json(json!({ "version": env!("CARGO_PKG_VERSION") }))))
        .route("/v1/hub", get(hub))
        .route("/v1/connect/{hub}", get(connect))
        .route("/v1/accept/{connection}", get(accept))
        .route("/v1/hubs", get(hubs))
        .merge(sign_in)
        .with_state(relay)
}

/// Returns once `stop` is there and the last connections have ended.
pub async fn serve(
    listener: TcpListener,
    relay: Relay,
    stop: impl Future<Output = ()> + Send + 'static,
) -> io::Result<()> {
    // Otherwise a short message can wait 40 ms for the one before it.
    let listener = listener.tap_io(|connection| {
        connection.set_nodelay(true).ok();
    });
    let stopping = relay.clone();
    let stopped = async move {
        stop.await;
        stopping.stop();
    };
    axum::serve(listener, routes(relay)).with_graceful_shutdown(stopped).await
}

/// The usual buffers take most of the memory that a quiet connection needs.
fn small(upgrade: WebSocketUpgrade, largest: usize) -> WebSocketUpgrade {
    upgrade.max_message_size(largest).max_frame_size(largest).read_buffer_size(largest.min(16 * 1024))
}

struct Refused(Error);

impl From<Error> for Refused {
    fn from(error: Error) -> Self {
        Self(error)
    }
}

impl IntoResponse for Refused {
    fn into_response(self) -> Response {
        let status = match self.0.kind() {
            ErrorKind::NotFound => StatusCode::NOT_FOUND,
            ErrorKind::Limited => StatusCode::TOO_MANY_REQUESTS,
            ErrorKind::Denied => StatusCode::FORBIDDEN,
            ErrorKind::Unauthenticated => StatusCode::UNAUTHORIZED,
            _ => {
                tracing::error!("a request failed: {}", self.0);
                StatusCode::INTERNAL_SERVER_ERROR
            }
        };
        let error = json!({ "code": self.0.code(), "message": self.0.message() });
        (status, Json(json!({ "error": error }))).into_response()
    }
}

fn bearer(headers: &HeaderMap) -> &str {
    let token = headers.get(AUTHORIZATION).and_then(|value| value.to_str().ok()?.strip_prefix("Bearer "));
    token.unwrap_or_default()
}

/// Ends with the session of whoever opened the connection.
pub(crate) async fn signed_out(guest: Option<&Guest>) {
    match guest {
        Some(guest) => guest.ended().cancelled().await,
        None => pending().await,
    }
}

/// The caller's own hubs that are connected now.
async fn hubs(State(relay): State<Relay>, headers: HeaderMap) -> Result<Response, Refused> {
    let guest = relay.guest(bearer(&headers)).await?;
    let nobody = || Error::not_found("no_sign_in", "This relay doesn't know whose hubs it has.");
    let hubs = relay.hubs_of(&guest.ok_or_else(nobody)?).into_iter();
    let hubs =
        hubs.map(|(hub, About { name, version })| json!({ "hub": hub, "name": name, "version": version }));
    Ok(Json(json!({ "hubs": hubs.collect::<Vec<_>>() })).into_response())
}

/// A hub keeps this open, and hears about every app that wants to reach it.
async fn hub(
    State(relay): State<Relay>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Result<Response, Refused> {
    let access = headers.get(ACCESS).and_then(|access| access.to_str().ok()).unwrap_or_default();
    let guest = relay.guest(access).await?;
    let registration = relay.register(bearer(&headers), guest)?;
    // Most hubs have few passes, so the buffer stays small.
    let upgrade = small(upgrade, LONGEST).read_buffer_size(1024);
    Ok(upgrade.on_upgrade(|socket| keep(socket, registration)))
}

async fn keep(mut socket: WebSocket, mut registration: Registration) {
    let mut pings = interval(PING);
    let mut heard = tokio::time::Instant::now();
    let told = registration.told.take().map(|mark| Message::text(json!({ "told": mark }).to_string()));
    if let Some(told) = told
        && !matches!(timeout(PATIENCE, socket.send(told)).await, Ok(Ok(())))
    {
        return;
    }
    loop {
        let message = select! {
            () = registration.ended.cancelled() => break,
            () = signed_out(registration.guest.as_ref()) => break,
            Some(connection) = registration.news.recv() => Message::text(connection),
            Some(connection) = registration.strangers.recv() => {
                Message::text(json!({ "outside": connection }).to_string())
            }
            next = socket.recv() => match next {
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {
                    heard = tokio::time::Instant::now();
                    continue;
                }
                Some(Ok(Message::Text(text))) => {
                    if let Some(words) = LastWords::read(&text) {
                        registration.leave(words);
                        continue;
                    }
                    let Some(said) = Said::read(&text) else { break };
                    let outside = said.outside;
                    registration.describe(said);
                    if !outside {
                        continue;
                    }
                    Message::text(json!({ "address": registration.web_address() }).to_string())
                }
                _ => break,
            },
            _ = pings.tick() => if heard.elapsed() < SILENCE { Message::Ping(Bytes::new()) } else { break },
        };
        if !matches!(timeout(PATIENCE, socket.send(message)).await, Ok(Ok(()))) {
            break;
        }
    }
    // Before the goodbye, so that a new app doesn't wait for a hub that is gone.
    drop(registration);
    timeout(PATIENCE, socket.send(Message::Close(None))).await.ok();
}

/// The half of an app, or of a machine with a pass from this hub.
async fn connect(
    State(relay): State<Relay>,
    Path(hub): Path<String>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Result<Response, Refused> {
    let shown = bearer(&headers);
    let (waiting, guest, pass) = if let Some((waiting, ended)) = relay.wait_with_pass(&hub, shown)? {
        (waiting, None, Some(ended))
    } else {
        let guest = relay.guest(shown).await?;
        (relay.wait_for(&hub, guest.as_ref())?, guest, None)
    };
    let stop = relay.stopped();
    let upgrade = small(upgrade, LARGEST);
    Ok(upgrade.on_upgrade(async move |socket| {
        let hub = waiting.hub.clone();
        select! {
            () = stop.cancelled() => {}
            () = signed_out(guest.as_ref()) => {}
            () = signed_out(hub.as_ref()) => {}
            () = taken_back(pass) => {}
            () = join(socket, waiting) => {}
        }
    }))
}

async fn taken_back(pass: Option<CancellationToken>) {
    match pass {
        Some(pass) => pass.cancelled().await,
        None => pending().await,
    }
}

async fn join(socket: WebSocket, mut waiting: Waiting) {
    if let Ok(Ok(other)) = timeout(PATIENCE, &mut waiting.other).await {
        pipe(socket, other).await;
    }
}

/// The hub's half.
async fn accept(
    State(relay): State<Relay>,
    Path(connection): Path<String>,
    upgrade: WebSocketUpgrade,
) -> Result<Response, Refused> {
    let waiting = relay.take(&connection)?;
    let upgrade = small(upgrade, LARGEST);
    Ok(upgrade.on_upgrade(async move |socket| {
        waiting.send(socket).ok();
    }))
}
