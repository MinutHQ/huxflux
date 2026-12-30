//! Plays Apple and Google. It writes down what it gets, and fails as it is told.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
};

use axum::{
    Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, HeaderName, StatusCode, Uri, Version},
    response::{IntoResponse, Response},
};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use tokio::{net::TcpListener, sync::Semaphore};

#[derive(Clone, Debug)]
pub(crate) struct Request {
    pub(crate) version: Version,
    pub(crate) path: String,
    pub(crate) headers: HeaderMap,
    pub(crate) body: Bytes,
}

impl Request {
    pub(crate) fn header(&self, name: &str) -> &str {
        self.headers.get(name).map_or("", |value| value.to_str().unwrap())
    }

    pub(crate) fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap()
    }

    /// The header and claims of the token that says who sends.
    pub(crate) fn token(&self) -> (Value, Value) {
        parts(self.header("authorization").split_once(' ').unwrap().1)
    }
}

pub(crate) fn parts(token: &str) -> (Value, Value) {
    let mut parts = token.split('.');
    let mut next =
        || serde_json::from_slice(&BASE64_URL_SAFE_NO_PAD.decode(parts.next().unwrap()).unwrap()).unwrap();
    (next(), next())
}

type Answer = (u16, Value, Option<u64>);

#[derive(Default)]
struct Inner {
    received: Mutex<Vec<Request>>,
    sign_ins: Mutex<Vec<String>>,
    answers: Mutex<VecDeque<Answer>>,
    sign_in_answers: Mutex<VecDeque<Answer>>,
    slow: Mutex<Option<Arc<Semaphore>>>,
}

#[derive(Clone)]
pub(crate) struct Platform {
    pub(crate) url: String,
    inner: Arc<Inner>,
}

impl Platform {
    pub(crate) async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let platform = Self { url, inner: Arc::default() };
        let app = Router::new().fallback(answer).with_state(platform.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        platform
    }

    /// The next request gets this answer, and later ones succeed again.
    pub(crate) fn fail(&self, status: u16, body: Value) {
        self.inner.answers.lock().unwrap().push_back((status, body, None));
    }

    pub(crate) fn fail_after(&self, status: u16, seconds: u64) {
        self.inner.answers.lock().unwrap().push_back((status, Value::Null, Some(seconds)));
    }

    pub(crate) fn fail_sign_in(&self, status: u16) {
        self.inner.sign_in_answers.lock().unwrap().push_back((status, json!({ "error": "x" }), None));
    }

    /// Answers only as many as the semaphore allows from now on.
    pub(crate) fn wait_for(&self, allowed: Arc<Semaphore>) {
        *self.inner.slow.lock().unwrap() = Some(allowed);
    }

    pub(crate) fn received(&self) -> Vec<Request> {
        self.inner.received.lock().unwrap().clone()
    }

    pub(crate) fn last(&self) -> Request {
        self.received().pop().unwrap()
    }

    pub(crate) fn sign_ins(&self) -> Vec<String> {
        self.inner.sign_ins.lock().unwrap().clone()
    }
}

async fn answer(
    State(platform): State<Platform>,
    version: Version,
    uri: Uri,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let inner = &platform.inner;
    if uri.path() == "/token" {
        let count = {
            let mut sign_ins = inner.sign_ins.lock().unwrap();
            sign_ins.push(String::from_utf8(body.to_vec()).unwrap());
            sign_ins.len()
        };
        let planned = inner.sign_in_answers.lock().unwrap().pop_front();
        let granted = json!({ "access_token": format!("access-{count}"), "expires_in": 3600 });
        return respond(planned.unwrap_or((200, granted, None)));
    }
    inner.received.lock().unwrap().push(Request { version, path: uri.path().into(), headers, body });
    let slow = inner.slow.lock().unwrap().clone();
    if let Some(allowed) = slow {
        allowed.acquire().await.unwrap().forget();
    }
    let planned = inner.answers.lock().unwrap().pop_front();
    respond(planned.unwrap_or((200, json!({}), None)))
}

fn respond((status, body, after): Answer) -> Response {
    let after = after.map(|seconds| [(HeaderName::from_static("retry-after"), seconds.to_string())]);
    (StatusCode::from_u16(status).unwrap(), after, axum::Json(body)).into_response()
}
