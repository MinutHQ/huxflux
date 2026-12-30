use std::time::Duration;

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
};
use huxflux_kernel::{Error, ErrorKind};
use serde_json::json;
use tokio::{
    select,
    time::{interval, timeout},
};

use crate::{
    relay_hubs::{Registration, Relay, Waiting},
    relay_pipe::{LARGEST, PING, SILENCE, pipe},
};

/// How long a hub gets to open its half.
const PATIENCE: Duration = Duration::from_secs(10);

pub fn routes(relay: Relay) -> Router {
    Router::new()
        .route("/health", get(async || Json(json!({ "version": env!("CARGO_PKG_VERSION") }))))
        .route("/v1/hub", get(hub))
        .route("/v1/connect/{hub}", get(connect))
        .route("/v1/accept/{connection}", get(accept))
        .with_state(relay)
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
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        };
        let error = json!({ "code": self.0.code(), "message": self.0.message() });
        (status, Json(json!({ "error": error }))).into_response()
    }
}

/// A hub keeps this open, and hears about every app that wants to reach it.
async fn hub(
    State(relay): State<Relay>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Result<Response, Refused> {
    let token = headers.get(AUTHORIZATION).and_then(|value| value.to_str().ok()?.strip_prefix("Bearer "));
    let registration = relay.register(token.unwrap_or_default())?;
    Ok(upgrade.max_message_size(1024).on_upgrade(|socket| keep(socket, registration)))
}

async fn keep(mut socket: WebSocket, mut registration: Registration) {
    let mut pings = interval(PING);
    let mut heard = tokio::time::Instant::now();
    loop {
        let message = select! {
            () = registration.ended.cancelled() => break,
            Some(connection) = registration.news.recv() => Message::text(connection),
            next = socket.recv() => match next {
                Some(Ok(Message::Ping(_) | Message::Pong(_))) => {
                    heard = tokio::time::Instant::now();
                    continue;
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

/// An app's half.
async fn connect(
    State(relay): State<Relay>,
    Path(hub): Path<String>,
    upgrade: WebSocketUpgrade,
) -> Result<Response, Refused> {
    let waiting = relay.wait_for(&hub)?;
    let stop = relay.stopped();
    let upgrade = upgrade.max_message_size(LARGEST).max_frame_size(LARGEST);
    Ok(upgrade.on_upgrade(async move |socket| {
        select! { () = stop.cancelled() => {}, () = join(socket, waiting) => {} }
    }))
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
    let upgrade = upgrade.max_message_size(LARGEST).max_frame_size(LARGEST);
    Ok(upgrade.on_upgrade(async move |socket| {
        waiting.send(socket).ok();
    }))
}
