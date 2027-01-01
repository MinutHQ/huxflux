//! Another agent system whose user is always signed in, with bots that say what a test wrote for them.
#![expect(clippy::indexing_slicing, reason = "a missing field ends the request, and the test then fails")]

use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    sync::{Arc, Mutex},
};

use axum::{
    Form, Json, Router,
    body::Bytes,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use reqwest::{Client, redirect::Policy};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::net::TcpListener;
use url::Url;

type Fields = HashMap<String, String>;

/// The smallest picture that there is.
const PICTURE: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR";

#[derive(Clone)]
pub struct OtherSystem {
    pub url: String,
    known: Arc<Mutex<Known>>,
}

#[derive(Default)]
struct Known {
    name: String,
    /// The page about the app that signs in.
    client: String,
    /// By the code that the app gets for it.
    asked: HashMap<String, Fields>,
    /// What works now: the token and what renews it.
    token: String,
    refresh: String,
    grants: usize,
    /// How requests for a new token end, if not well.
    token_status: u16,
    bots: BTreeMap<String, Value>,
    /// What the hub said last about itself.
    link: Option<Value>,
    keys: BTreeMap<String, String>,
    says: HashMap<String, VecDeque<(u16, Value)>>,
    tasks: HashMap<String, Value>,
    heard: Vec<(String, Value)>,
}

impl OtherSystem {
    /// `client` is what the page about the app says. It has one bot, "Helper", with the ID `helper`.
    pub async fn start(client: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://localhost:{}", listener.local_addr().unwrap().port());
        let (name, client) = ("Northwind".into(), client.to_owned());
        let known = Known { name, client, token_status: 200, ..Known::default() };
        let this = Self { url, known: Arc::new(Mutex::new(known)) };
        this.has_bot("helper", "Helper");
        let routes = Router::new()
            .route("/client.json", get(client_page))
            .route("/.well-known/linked-agents", get(describe))
            .route("/.well-known/oauth-protected-resource/api", get(protected))
            .route("/.well-known/oauth-authorization-server", get(issuer))
            .route("/authorize", get(authorize))
            .route("/token", post(token))
            .route("/revoke", post(revoke))
            .route("/picture", get(async || PICTURE))
            .route("/api/me", get(me))
            .route("/api/agents", get(agents))
            .route("/api/link", get(linked).put(link).delete(end))
            .route("/bots/{bot}/message:send", post(hear))
            .route("/bots/{bot}/tasks/{task}", get(task))
            .with_state(this.clone());
        tokio::spawn(async move { axum::serve(listener, routes).await });
        this
    }

    pub fn client_page(&self) -> Url {
        format!("{}/client.json", self.url).parse().unwrap()
    }

    /// Without it, it is "Northwind".
    pub fn is_called(&self, name: &str) {
        name.clone_into(&mut self.known.lock().unwrap().name);
    }

    pub fn has_bot(&self, id: &str, name: &str) {
        let address = format!("{}/bots/{id}", self.url);
        self.lists(id, name, &address);
    }

    /// Says that a bot is at this address.
    pub fn lists(&self, id: &str, name: &str, address: &str) {
        let interface = json!({ "url": address, "protocolBinding": "HTTP+JSON", "protocolVersion": "1.0" });
        let card = json!({
            "name": name, "description": "Looks after the mail", "iconUrl": format!("{}/picture", self.url),
            "supportedInterfaces": [interface],
        });
        let people = json!([{ "id": "kim", "name": "Kim" }]);
        let bot = json!({ "id": id, "card": card, "people": people });
        self.known.lock().unwrap().bots.insert(id.into(), bot);
    }

    pub fn lists_no_more(&self, id: &str) {
        self.known.lock().unwrap().bots.remove(id);
    }

    /// What the browser comes back with after the user signed in at `address`.
    pub async fn sign_in(&self, address: &str) -> String {
        let browser = Client::builder().no_proxy().redirect(Policy::none()).build().unwrap();
        let response = browser.get(address).send().await.unwrap();
        response.headers()["location"].to_str().unwrap().to_owned()
    }

    /// What a bot answers next, in the form of A2A. Without one it says that it heard the message.
    pub fn will_answer(&self, bot: &str, status: u16, answer: Value) {
        self.known.lock().unwrap().says.entry(bot.into()).or_default().push_back((status, answer));
    }

    pub fn will_say(&self, bot: &str, text: &str) {
        self.will_answer(bot, 200, json!({ "message": { "parts": [{ "text": text }] } }));
    }

    /// How a task goes now.
    pub fn set_task(&self, id: &str, task: Value) {
        self.known.lock().unwrap().tasks.insert(id.into(), task);
    }

    /// Every message that the bots got, each with its bot.
    pub fn heard(&self) -> Vec<(String, Value)> {
        self.known.lock().unwrap().heard.clone()
    }

    /// What the hub said last about itself. `None` if nothing is linked.
    pub fn link(&self) -> Option<Value> {
        self.known.lock().unwrap().link.clone()
    }

    /// With which a bot comes to the hub.
    pub fn key(&self, bot: &str) -> Option<String> {
        self.known.lock().unwrap().keys.get(bot).cloned()
    }

    /// The token doesn't work any more, but it can be renewed.
    pub fn forget_token(&self) {
        self.known.lock().unwrap().token = "forgotten".into();
    }

    /// How it answers when the hub wants a new token.
    pub fn renewals_end_with(&self, status: u16) {
        self.known.lock().unwrap().token_status = status;
    }

    pub fn renewals(&self) -> usize {
        self.known.lock().unwrap().grants - 1
    }

    fn is_signed_in(&self, headers: &HeaderMap) -> bool {
        let token = &self.known.lock().unwrap().token;
        headers.get("authorization").is_some_and(|given| *given == *format!("Bearer {token}"))
    }
}

fn no_token() -> Response {
    StatusCode::UNAUTHORIZED.into_response()
}

async fn client_page(State(this): State<OtherSystem>) -> String {
    this.known.lock().unwrap().client.clone()
}

async fn describe(State(this): State<OtherSystem>) -> Json<Value> {
    Json(json!({ "versions": [1], "name": this.known.lock().unwrap().name, "api": "/api" }))
}

async fn protected(State(OtherSystem { url, .. }): State<OtherSystem>) -> Json<Value> {
    Json(json!({ "resource": format!("{url}/api"), "authorization_servers": [url] }))
}

async fn issuer(State(OtherSystem { url, .. }): State<OtherSystem>) -> Json<Value> {
    Json(json!({
        "issuer": url, "authorization_endpoint": format!("{url}/authorize"),
        "token_endpoint": format!("{url}/token"), "revocation_endpoint": format!("{url}/revoke"),
        "code_challenge_methods_supported": ["S256"], "client_id_metadata_document_supported": true,
        "authorization_response_iss_parameter_supported": true,
    }))
}

async fn authorize(State(this): State<OtherSystem>, Query(asked): Query<Fields>) -> Redirect {
    let mut back: Url = asked["redirect_uri"].parse().unwrap();
    let mut known = this.known.lock().unwrap();
    let code = format!("code-{}", known.asked.len());
    let pairs = [("code", &code), ("state", &asked["state"]), ("iss", &this.url)];
    back.query_pairs_mut().extend_pairs(pairs);
    known.asked.insert(code, asked);
    Redirect::to(back.as_str())
}

async fn token(State(this): State<OtherSystem>, Form(sent): Form<Fields>) -> Response {
    let mut known = this.known.lock().unwrap();
    let is_right = if sent["grant_type"] == "refresh_token" {
        if known.token_status != 200 {
            let status = StatusCode::from_u16(known.token_status).unwrap();
            return (status, Json(json!({ "error": "invalid_grant" }))).into_response();
        }
        sent["refresh_token"] == known.refresh
    } else {
        let challenge = BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(&sent["code_verifier"]));
        known.asked.remove(&sent["code"]).is_some_and(|asked| asked["code_challenge"] == challenge)
    };
    if !is_right {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "invalid_grant" }))).into_response();
    }
    known.grants += 1;
    (known.token, known.refresh) = (format!("token-{}", known.grants), format!("refresh-{}", known.grants));
    let granted = json!({
        "access_token": known.token, "token_type": "Bearer", "expires_in": 3600, "refresh_token": known.refresh,
    });
    Json(granted).into_response()
}

async fn revoke(State(this): State<OtherSystem>, Form(sent): Form<Fields>) {
    let mut known = this.known.lock().unwrap();
    if sent["token"] == known.refresh {
        (known.token, known.refresh) = ("revoked".into(), "revoked".into());
    }
}

async fn me(State(this): State<OtherSystem>, headers: HeaderMap) -> Response {
    if !this.is_signed_in(&headers) {
        return no_token();
    }
    Json(json!({ "id": "robin", "name": "Robin" })).into_response()
}

async fn agents(State(this): State<OtherSystem>, headers: HeaderMap) -> Response {
    if !this.is_signed_in(&headers) {
        return no_token();
    }
    let all: Vec<_> = this.known.lock().unwrap().bots.values().cloned().collect();
    Json(json!({ "agents": all })).into_response()
}

async fn linked(State(this): State<OtherSystem>, headers: HeaderMap) -> Response {
    if this.is_signed_in(&headers) { Json(this.link()).into_response() } else { no_token() }
}

async fn link(State(this): State<OtherSystem>, headers: HeaderMap, Json(news): Json<Value>) -> Response {
    if !this.is_signed_in(&headers) {
        return no_token();
    }
    let mut known = this.known.lock().unwrap();
    let old = std::mem::take(&mut known.keys);
    for agent in news["agents"].as_array().unwrap() {
        let id = agent["id"].as_str().unwrap();
        let key = agent["key"].as_str().map(str::to_owned).or_else(|| old.get(id).cloned());
        known.keys.insert(id.into(), key.unwrap());
    }
    known.link = Some(news);
    StatusCode::NO_CONTENT.into_response()
}

async fn end(State(this): State<OtherSystem>, headers: HeaderMap) -> Response {
    if !this.is_signed_in(&headers) {
        return no_token();
    }
    let mut known = this.known.lock().unwrap();
    (known.link, known.keys) = (None, BTreeMap::new());
    StatusCode::NO_CONTENT.into_response()
}

async fn hear(
    State(this): State<OtherSystem>,
    Path(bot): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    if !this.is_signed_in(&headers) {
        return no_token();
    }
    if headers.get("a2a-version").is_none_or(|version| version != "1.0") {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let message = serde_json::from_slice::<Value>(&body).unwrap()["message"].take();
    let mut known = this.known.lock().unwrap();
    let text = message["parts"][0]["text"].as_str().unwrap();
    let usual =
        json!({ "message": { "contextId": "talk", "parts": [{ "text": format!("I heard: {text}") }] } });
    known.heard.push((bot.clone(), message));
    let next = known.says.get_mut(&bot).and_then(VecDeque::pop_front);
    let (status, answer) = next.unwrap_or((200, usual));
    (StatusCode::from_u16(status).unwrap(), Json(answer)).into_response()
}

async fn task(
    State(this): State<OtherSystem>,
    Path((_, task)): Path<(String, String)>,
    headers: HeaderMap,
) -> Response {
    if !this.is_signed_in(&headers) {
        return no_token();
    }
    match this.known.lock().unwrap().tasks.get(&task) {
        Some(task) => Json(task).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}
