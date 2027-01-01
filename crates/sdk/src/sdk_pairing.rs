//! How an app gets its access to a hub.

use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use huxflux_kernel::is_protected;
use huxflux_tunnel::{App, Link};
use hyper::{
    Method, Request, StatusCode,
    client::conn::http1,
    header::{CONTENT_TYPE, HOST},
};
use hyper_util::rt::TokioIo;
use reqwest::Client;
use serde::Deserialize;
use serde_json::json;
use tokio::time::timeout;
use url::Url;

use crate::sdk_problem::{Problem, Result};

/// What a hub answers to this is short.
const LARGEST: usize = 64 * 1024;
const PATIENCE: Duration = Duration::from_secs(20);
const PATH: &str = "/v1/clients/pair";

#[derive(Deserialize)]
pub(crate) struct Paired {
    pub(crate) id: String,
    pub(crate) token: String,
}

#[derive(Deserialize)]
struct Refused {
    error: Problem,
}

fn read(status: StatusCode, text: &[u8]) -> Result<Paired> {
    if status.is_success() {
        return serde_json::from_slice(text)
            .map_err(|_| Problem::unavailable("Something else answers there."));
    }
    let refused = serde_json::from_slice(text).map(|Refused { error }| error);
    Err(refused.unwrap_or_else(|_| Problem::unavailable(format!("It answered {status}."))))
}

/// Without protection, anyone in the same network could read the token.
pub(crate) fn home(address: &str) -> Result<Url> {
    let wrong = || Problem::new("invalid_address", "This is not the address of a hub.");
    let url: Url = address.trim().parse().map_err(|_| wrong())?;
    if !["http", "https"].contains(&url.scheme()) {
        return Err(wrong());
    }
    if !is_protected(&url) {
        let text = "This address isn't protected by HTTPS. Use the link or QR code of the hub instead.";
        return Err(Problem::new("not_protected", text));
    }
    Ok(url)
}

/// With a code that the user types. Only at home, because a relay could pretend to be the hub.
pub(crate) async fn pair_at_home(http: &Client, home: &Url, code: &str, name: &str) -> Result<Paired> {
    let url = format!("{}{PATH}", home.as_str().trim_end_matches('/'));
    let sent = http.post(url).timeout(PATIENCE).json(&json!({ "code": code, "name": name })).send().await;
    let answer = sent.map_err(|_| Problem::unavailable("Nothing answers there."))?;
    let status = answer.status();
    let text = answer.bytes().await.map_err(|_| Problem::unavailable("The connection was lost."))?;
    read(status, &text)
}

/// With the link, which also says how to know the hub.
pub(crate) async fn pair_by_link(app: &App, link: &Link, name: &str) -> Result<Paired> {
    let lost = |_| Problem::unavailable("The connection was lost.");
    let pair = async {
        let (mut open, serving) = http1::handshake(TokioIo::new(app.connect().await?)).await.map_err(lost)?;
        let serving = tokio_util::task::AbortOnDropHandle::new(tokio::spawn(serving));
        let content = json!({ "code": link.code, "name": name }).to_string();
        let request = Request::builder()
            .method(Method::POST)
            .uri(PATH)
            .header(HOST, "hub")
            .header(CONTENT_TYPE, "application/json")
            .body(Full::new(Bytes::from(content)))
            .map_err(Problem::internal)?;
        let answer = open.send_request(request).await.map_err(lost)?;
        let status = answer.status();
        let text = Limited::new(answer.into_body(), LARGEST).collect().await;
        let text = text.map_err(|_| Problem::unavailable("The connection was lost."))?.to_bytes();
        drop(serving);
        read(status, &text)
    };
    timeout(PATIENCE, pair).await.map_err(|_| Problem::unavailable("It took too long."))?
}
