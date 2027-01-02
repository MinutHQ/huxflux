use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
};

use axum::{
    Extension, Router,
    body::Bytes,
    extract::State,
    http::{HeaderMap, StatusCode, Uri},
    middleware::from_fn,
    response::{IntoResponse, Response},
    routing::get,
};
use huxflux_commonartifacts::sha256;
use huxflux_exchange::{Exchange, ask_home_first};
use huxflux_kernel::ArtifactId;
use huxflux_policy::Caller::User;
use huxflux_testkit::Hub;
use huxflux_web::Web;
use reqwest::{Method, RequestBuilder};
use serde_json::{Value, json};
use tokio::net::TcpListener;

use crate::support::{Home, hub, ok};

/// A hub as its user's apps reach it.
pub(crate) struct App {
    pub(crate) hub: Hub,
    pub(crate) exchange: Exchange,
    url: String,
    http: reqwest::Client,
    commands: AtomicU32,
}

async fn serve(router: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://localhost:{}", listener.local_addr().unwrap().port());
    tokio::spawn(async move { axum::serve(listener, router).await });
    url
}

pub(crate) async fn app() -> App {
    let page = async || include_str!("../../client.json");
    let page = serve(Router::new().route("/client.json", get(page))).await;
    app_with(&format!("{page}/client.json")).await
}

/// One that is described there.
pub(crate) async fn app_with(client_page: &str) -> App {
    let hub = hub();
    let web = Web::new(hub.store.clone());
    let exchange = Exchange::new(web.clone(), hub.files.clone()).unwrap();
    let exchange = exchange.with_client_page(client_page.parse().unwrap());
    let (api, _) = huxflux_exchange::routes().merge(huxflux_artifacts::routes()).split_for_parts();
    let router = api
        .layer(from_fn(ask_home_first))
        .layer(Extension(User))
        .layer(Extension(hub.files.clone()))
        .layer(Extension(exchange.clone()))
        .with_state(web);
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    App { hub, exchange, url: serve(router).await, http, commands: AtomicU32::new(0) }
}

impl App {
    pub(crate) fn ask(&self, method: Method, path: &str) -> RequestBuilder {
        let key = self.commands.fetch_add(1, Ordering::Relaxed);
        self.http
            .request(method, format!("{}{path}", self.url))
            .header("idempotency-key", format!("app-{key}"))
    }

    pub(crate) async fn get(&self, path: &str) -> Value {
        ok(self.ask(Method::GET, path)).await
    }

    pub(crate) async fn post(&self, path: &str, content: Value) -> Value {
        ok(self.ask(Method::POST, path).json(&content)).await
    }

    /// The code of a refusal.
    pub(crate) async fn refused(&self, method: Method, path: &str, content: Value) -> String {
        let response = self.ask(method, path).json(&content).send().await.unwrap();
        let status = response.status();
        let problem: Value = response.json().await.unwrap_or_default();
        assert!(!status.is_success(), "{path} {problem}");
        problem["error"]["code"].as_str().unwrap_or_default().into()
    }

    /// The ID of the server.
    pub(crate) async fn connect(&self, url: &str, token: &str) -> String {
        let made = self.post("/v1/artifact-servers", json!({ "url": url, "token": token })).await;
        made["id"].as_str().unwrap().into()
    }

    pub(crate) async fn open(&self, server: &str, there: &Value) -> ArtifactId {
        let path = format!("/v1/artifact-servers/{server}/artifacts");
        self.post(&path, json!({ "id": there["id"] })).await["id"].as_str().unwrap().parse().unwrap()
    }
}

impl Home {
    pub(crate) fn address(&self) -> String {
        self.url.replace("127.0.0.1", "localhost")
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Answer {
    pub(crate) status: u16,
    pub(crate) location: String,
    pub(crate) body: String,
}

/// A request that a stand-in got.
#[derive(Clone, Debug)]
pub(crate) struct Seen {
    pub(crate) path: String,
    pub(crate) query: String,
    pub(crate) token: String,
    pub(crate) key: String,
    pub(crate) body: String,
}

/// A server that says exactly what a test wants. An address that starts with `agent ` is for requests for agents.
#[derive(Clone, Default)]
pub(crate) struct Fake {
    pub(crate) url: String,
    answers: Arc<Mutex<HashMap<String, Answer>>>,
    seen: Arc<Mutex<Vec<Seen>>>,
}

async fn reply(State(fake): State<Fake>, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let text = |name| headers.get(name).and_then(|value| value.to_str().ok()).unwrap_or_default().to_owned();
    let path = uri.path().to_owned();
    let seen = Seen {
        path: path.clone(),
        query: uri.query().unwrap_or_default().into(),
        token: text("authorization"),
        key: text("idempotency-key"),
        body: String::from_utf8_lossy(&body).into_owned(),
    };
    fake.seen.lock().unwrap().push(seen);
    let answers = fake.answers.lock().unwrap();
    // With what follows a question mark, if a test says so.
    let exact = uri.query().and_then(|_| answers.get(&uri.to_string()));
    let special = (text("common-artifacts-for") == "agent").then(|| answers.get(&format!("agent {path}")));
    let found = exact.or(special.flatten()).or_else(|| answers.get(&path)).cloned();
    let found = found.unwrap_or(Answer { status: 404, ..Answer::default() });
    let status = StatusCode::from_u16(found.status).unwrap();
    (status, [("location", found.location)], found.body).into_response()
}

pub(crate) async fn fake() -> Fake {
    let fake = Fake::default();
    let url = serve(Router::new().fallback(reply).with_state(fake.clone())).await;
    let fake = Fake { url, ..fake };
    let about = json!({
        "versions": [1], "name": "Stand-in", "api": "/api", "auth": ["token"],
        "features": ["push", "comments", "data"],
    });
    fake.says("/.well-known/common-artifacts", &about);
    fake.says("/api/me", &json!({ "id": "ada", "name": "Ada" }));
    fake
}

impl Fake {
    pub(crate) fn answers(&self, path: &str, answer: Answer) {
        self.answers.lock().unwrap().insert(path.into(), answer);
    }

    pub(crate) fn says(&self, path: &str, body: &Value) {
        self.answers(path, Answer { status: 200, body: body.to_string(), ..Answer::default() });
    }

    pub(crate) fn seen(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }

    /// Has a page under the ID `page`, whose agents may read it. Returns what it says about it.
    pub(crate) fn has(&self, html: &str) -> Value {
        let hash = sha256(html.as_bytes());
        let file = json!({ "path": "index.html", "type": "text/html", "size": html.len(), "sha256": hash });
        let manifest = json!({
            "format": 1, "kind": "html", "title": "Page", "entry": "index.html", "text": "a", "files": [file],
        });
        let (manifest, body) = (manifest.to_string(), html.to_owned());
        let current = sha256(manifest.as_bytes());
        let text = |body| Answer { status: 200, body, ..Answer::default() };
        self.answers(&format!("/api/artifacts/page/versions/{current}"), text(manifest));
        self.answers(&format!("/api/artifacts/page/files/{hash}"), text(body));
        let info = json!({
            "id": "page", "title": "Page", "kind": "html", "current": current,
            "updatedAt": "2026-10-04T12:00:00Z",
            "access": { "can": ["read", "write"], "agents": ["read"], "visibleTo": "shared" },
        });
        self.says("/api/artifacts/page", &info);
        info
    }
}
