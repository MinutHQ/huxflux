//! An identity provider that signs in whoever a test names, and a browser that goes there.
#![expect(clippy::indexing_slicing, reason = "a missing field ends the request, and the test then fails")]

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};

use axum::{
    Form, Json, Router,
    extract::{Query, State},
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
};
use base64::{Engine, prelude::BASE64_STANDARD, prelude::BASE64_URL_SAFE_NO_PAD};
use reqwest::{Client, RequestBuilder, redirect::Policy};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::net::TcpListener;
use url::Url;

pub const RELAY_ID: &str = "relay";
pub const RELAY_SECRET: &str = "a secret & more";

type Fields = HashMap<String, String>;

#[derive(Clone)]
pub struct IdentityProvider {
    pub issuer: String,
    known: Arc<Mutex<Known>>,
}

#[derive(Default)]
struct Known {
    /// What it says about whoever signs in next.
    claims: Value,
    /// What the relay asked for, by the code that it gets for it.
    codes: HashMap<String, Fields>,
    /// How often a code was exchanged or tried.
    exchanges: usize,
    keep_codes: bool,
    broken: bool,
}

impl IdentityProvider {
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let issuer = format!("http://{}", listener.local_addr().unwrap());
        let this = Self { issuer, known: Arc::default() };
        this.person("1", "alice@example.com");
        let routes = Router::new()
            .route("/.well-known/openid-configuration", get(describe))
            .route("/authorize", get(authorize))
            .route("/token", post(exchange))
            .with_state(this.clone());
        tokio::spawn(async move { axum::serve(listener, routes).await });
        this
    }

    /// Who signs in from now on.
    pub fn person(&self, id: &str, email: &str) {
        self.claims(json!({ "sub": id, "email": email, "email_verified": true }));
    }

    pub fn claims(&self, claims: Value) {
        self.known.lock().unwrap().claims = claims;
    }

    /// Takes the same code several times, as a careless provider would.
    pub fn keep_codes(&self) {
        self.known.lock().unwrap().keep_codes = true;
    }

    pub fn set_broken(&self, broken: bool) {
        self.known.lock().unwrap().broken = broken;
    }

    pub fn exchanges(&self) -> usize {
        self.known.lock().unwrap().exchanges
    }
}

async fn describe(State(this): State<IdentityProvider>) -> Response {
    if this.known.lock().unwrap().broken {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    let issuer = &this.issuer;
    let description = json!({
        "issuer": issuer, "authorization_endpoint": format!("{issuer}/authorize"),
        "token_endpoint": format!("{issuer}/token"),
    });
    Json(description).into_response()
}

async fn authorize(State(this): State<IdentityProvider>, Query(asked): Query<Fields>) -> Response {
    if asked["client_id"] != RELAY_ID || asked["code_challenge_method"] != "S256" {
        return StatusCode::BAD_REQUEST.into_response();
    }
    let mut known = this.known.lock().unwrap();
    let code = format!("code-{}", known.codes.len());
    let mut back: Url = asked["redirect_uri"].parse().unwrap();
    back.query_pairs_mut().append_pair("code", &code).append_pair("state", &asked["state"]);
    known.codes.insert(code, asked);
    Redirect::to(back.as_str()).into_response()
}

async fn exchange(
    State(this): State<IdentityProvider>,
    headers: HeaderMap,
    Form(sent): Form<Fields>,
) -> Response {
    let mut known = this.known.lock().unwrap();
    known.exchanges += 1;
    let secret: String = url::form_urlencoded::byte_serialize(RELAY_SECRET.as_bytes()).collect();
    let expected = format!("Basic {}", BASE64_STANDARD.encode(format!("{RELAY_ID}:{secret}")));
    let is_relay = headers.get(header::AUTHORIZATION).is_some_and(|given| *given == *expected);
    let asked = known.codes.get(&sent["code"]).cloned().filter(|asked| {
        let challenge = BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(&sent["code_verifier"]));
        asked["redirect_uri"] == sent["redirect_uri"] && asked["code_challenge"] == challenge
    });
    let Some(asked) = asked.filter(|_| is_relay) else {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "invalid_grant" }))).into_response();
    };
    if !known.keep_codes {
        known.codes.remove(&sent["code"]);
    }
    let mut claims = json!({
        "iss": this.issuer, "aud": RELAY_ID, "exp": 32_503_680_000_i64, "nonce": asked["nonce"],
    });
    for (name, value) in known.claims.as_object().unwrap() {
        claims[name] = value.clone();
    }
    let token = format!("e30.{}.c2ln", BASE64_URL_SAFE_NO_PAD.encode(claims.to_string()));
    Json(json!({ "access_token": "unused", "token_type": "Bearer", "id_token": token })).into_response()
}

/// Keeps cookies and follows links only when it is told to.
#[derive(Default)]
pub struct Browser {
    http: Option<Client>,
    pub cookie: Option<String>,
}

/// What a page or a redirect says.
#[derive(Debug)]
pub struct Page {
    pub status: u16,
    pub text: String,
    /// Where the browser goes next.
    pub to: Option<String>,
}

impl Browser {
    pub fn http(&mut self) -> &Client {
        let new = || Client::builder().no_proxy().redirect(Policy::none()).build().unwrap();
        self.http.get_or_insert_with(new)
    }

    pub async fn send(&mut self, mut request: RequestBuilder) -> Page {
        if let Some(cookie) = &self.cookie {
            request = request.header("cookie", cookie);
        }
        let response = request.send().await.unwrap();
        let header = |name| response.headers().get(name).map(|value| value.to_str().unwrap().to_owned());
        if let Some(cookie) = header("set-cookie") {
            self.cookie = Some(cookie.split(';').next().unwrap().to_owned());
        }
        let (status, to) = (response.status().as_u16(), header("location"));
        Page { status, to, text: response.text().await.unwrap() }
    }

    pub async fn open(&mut self, address: &str) -> Page {
        let request = self.http().get(address);
        self.send(request).await
    }

    /// Presses the button on the relay's page. `origin` is the page that has the button.
    pub async fn press(&mut self, address: &str, origin: &str) -> Page {
        let mut address: Url = address.parse().unwrap();
        let form = address.query().unwrap_or_default().to_owned();
        address.set_query(None);
        let request = self.http().post(address).header("origin", origin);
        self.send(request.header("content-type", "application/x-www-form-urlencoded").body(form)).await
    }

    /// Goes as far as the address with which the provider sends the browser back.
    pub async fn go_to_provider(&mut self, address: &str) -> String {
        let origin = address.parse::<Url>().unwrap().origin().ascii_serialization();
        let provider = self.press(address, &origin).await.to.expect("it should go to the provider");
        Self::default().open(&provider).await.to.unwrap()
    }

    /// All of it, as a person does.
    pub async fn sign_in(&mut self, address: &str) -> Page {
        assert_eq!(self.open(address).await.status, 200);
        let back = self.go_to_provider(address).await;
        self.open(&back).await
    }
}
