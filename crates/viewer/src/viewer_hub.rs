//! One encrypted connection to the hub for everything that an app does, made again when it is lost.

use std::{io, sync::Arc, time::Duration};

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited, combinators::UnsyncBoxBody};
use huxflux_kernel::{Error, ErrorKind, Result, Token};
use huxflux_tunnel::App;
use hyper::{
    Method, Request, Response, StatusCode,
    body::Incoming,
    client::conn::http2::{Builder, SendRequest},
    header::{AUTHORIZATION, CONTENT_TYPE, HeaderValue},
};
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;
use tokio::{sync::Mutex, time::Instant};

use crate::viewer_local::Used;

pub type Outgoing = UnsyncBoxBody<Bytes, io::Error>;

/// How much of one answer can be on its way before the app has read it. More is faster far away, and lets a big file
/// hold up everything else for longer.
const WINDOW: u32 = 256 * 1024;
/// Of all together. Above what all streams of a full preview can hold, so that slow ones can't stop the others.
const WINDOW_OF_ALL: u32 = WINDOW * 128;
const TO_SEND: usize = 64 * 1024;
/// A phone that changes its network notices only this way that the old connection is dead.
const PING: Duration = Duration::from_secs(15);
const PATIENCE: Duration = Duration::from_secs(10);
/// Many requests can wait for the same hub that is away. They shouldn't each find that out.
const STILL_AWAY: Duration = Duration::from_secs(1);
/// Of answers that are read as a whole.
const LARGEST: usize = 4 * 1024 * 1024;

#[derive(Clone)]
pub struct Hub(Arc<Inner>);

struct Inner {
    app: App,
    token: HeaderValue,
    way: Mutex<Way>,
    used: Used,
}

#[derive(Default)]
struct Way {
    open: Option<SendRequest<Outgoing>>,
    failed_at: Option<Instant>,
}

#[derive(Deserialize)]
struct Problem {
    error: Details,
}

#[derive(Deserialize)]
struct Details {
    code: String,
    message: String,
}

impl Hub {
    /// `token` is what the app got when it was paired. Connects with the first request.
    pub fn new(app: App, token: &Token) -> Result<Self> {
        let mut token = HeaderValue::from_str(&format!("Bearer {}", token.reveal()))
            .map_err(|_| Error::invalid("invalid_token", "This is not a token of a hub."))?;
        token.set_sensitive(true);
        Ok(Self(Arc::new(Inner { app, token, way: Mutex::default(), used: Used::default() })))
    }

    pub(crate) fn used(&self) -> &Used {
        &self.0.used
    }

    /// `path` as in the hub's API. Many can be sent at once, and none has to wait for another.
    pub async fn send(&self, method: Method, path: &str, body: Outgoing) -> Result<Response<Incoming>> {
        let request = Request::builder().method(method).uri(path);
        self.carry(request.body(body).map_err(Error::internal)?).await
    }

    /// The same with headers of its own. Adds the token, and says that it is JSON if nothing else is said.
    pub async fn carry(&self, mut request: Request<Outgoing>) -> Result<Response<Incoming>> {
        let path = request.uri().path_and_query().map_or("/", |path| path.as_str());
        *request.uri_mut() = format!("http://hub{path}").parse()?;
        let headers = request.headers_mut();
        headers.insert(AUTHORIZATION, self.0.token.clone());
        headers.entry(CONTENT_TYPE).or_insert(HeaderValue::from_static("application/json"));
        let mut way = self.way().await?;
        way.ready().await.map_err(|error| lost(&error))?;
        way.send_request(request).await.map_err(|error| lost(&error))
    }

    /// The next request makes a new connection, such as after the device has changed its network.
    pub async fn connect_again(&self) {
        *self.0.way.lock().await = Way::default();
    }

    /// Sends JSON, or nothing for `Null`, and reads the answer.
    pub async fn ask<T: DeserializeOwned>(&self, method: Method, path: &str, data: &Value) -> Result<T> {
        let content = if data.is_null() { Bytes::new() } else { serde_json::to_vec(data)?.into() };
        let answer = self.send(method, path, whole(content)).await?;
        let status = answer.status();
        let content = Limited::new(answer.into_body(), LARGEST).collect().await;
        let content = content.map_err(|error| unavailable(&error.to_string()))?.to_bytes();
        if !status.is_success() {
            return Err(refused(status, &content));
        }
        let content = if content.is_empty() { &b"null"[..] } else { &content };
        serde_json::from_slice(content).map_err(|error| unavailable(&error.to_string()))
    }

    async fn way(&self) -> Result<SendRequest<Outgoing>> {
        let mut way = self.0.way.lock().await;
        if let Some(open) = way.open.as_ref().filter(|open| !open.is_closed()) {
            return Ok(open.clone());
        }
        if way.failed_at.is_some_and(|at| at.elapsed() < STILL_AWAY) {
            return Err(unavailable("It was tried just now."));
        }
        way.open = None;
        match self.connect().await {
            Ok(open) => {
                *way = Way { open: Some(open.clone()), failed_at: None };
                Ok(open)
            }
            Err(error) => {
                way.failed_at = Some(Instant::now());
                Err(error)
            }
        }
    }

    async fn connect(&self) -> Result<SendRequest<Outgoing>> {
        let io = TokioIo::new(self.0.app.connect().await?);
        let mut http = Builder::new(TokioExecutor::new());
        http.timer(TokioTimer::new())
            .initial_stream_window_size(WINDOW)
            .initial_connection_window_size(WINDOW_OF_ALL)
            .max_send_buf_size(TO_SEND)
            .keep_alive_interval(PING)
            .keep_alive_timeout(PATIENCE)
            .keep_alive_while_idle(true);
        let (open, serving) = http.handshake(io).await.map_err(|error| lost(&error))?;
        // Ends when nobody can send any more.
        tokio::spawn(async move {
            if let Err(error) = serving.await {
                tracing::debug!("the connection to the hub ended: {error}");
            }
        });
        Ok(open)
    }
}

pub(crate) fn whole(content: Bytes) -> Outgoing {
    Full::new(content).map_err(|never| match never {}).boxed_unsync()
}

fn lost(error: &hyper::Error) -> Error {
    unavailable(&error.to_string())
}

fn unavailable(why: &str) -> Error {
    Error::not_found("hub_unavailable", format!("The hub can't be reached. {why}"))
}

/// The hub's own code is in the message, because codes here are fixed.
fn refused(status: StatusCode, content: &[u8]) -> Error {
    let text = match serde_json::from_slice(content) {
        Ok(Problem { error: Details { code, message } }) => format!("{message} ({code})"),
        Err(_) => format!("It answered {status}."),
    };
    let (kind, code) = match status {
        StatusCode::NOT_FOUND => (ErrorKind::NotFound, "not_found"),
        StatusCode::UNAUTHORIZED => (ErrorKind::Unauthenticated, "not_paired"),
        StatusCode::CONFLICT => (ErrorKind::Conflict, "conflict"),
        StatusCode::TOO_MANY_REQUESTS => (ErrorKind::Limited, "limited"),
        _ => (ErrorKind::Invalid, "refused"),
    };
    Error::new(kind, code, text)
}
