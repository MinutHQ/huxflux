pub(crate) mod merges;
pub(crate) mod pull;
pub(crate) mod server;
pub(crate) mod world;

use std::sync::Arc;

use huxflux_github::{Ask, Connection, Github, Method, Reply};
use huxflux_pulls::{HostError, HostErrorKind};
use huxflux_store::Clock;
use server::Server;

pub(crate) const START: &str = "2026-01-05T08:00:00Z";

/// Sends requests to the server of the test, without starting a program for each.
pub(crate) struct Direct {
    url: String,
    client: reqwest::Client,
}

#[async_trait::async_trait]
impl Connection for Direct {
    async fn send(&self, ask: Ask) -> Result<Reply, HostError> {
        let url = format!("{}/{}", self.url, ask.path);
        let mut request = match ask.method {
            Method::Get => self.client.get(url),
            Method::Post => self.client.post(url),
            Method::Put => self.client.put(url),
        };
        if let Some(body) = &ask.body {
            request = request.json(body);
        }
        if let Some(known) = ask.known {
            request = request.header("If-None-Match", known);
        }
        let failed = |error: reqwest::Error| HostError {
            kind: HostErrorKind::Unavailable,
            message: error.to_string(),
        };
        let reply = request.send().await.map_err(failed)?;
        let text = |value: &reqwest::header::HeaderValue| value.to_str().unwrap().to_owned();
        let headers = reply.headers().iter().map(|(name, value)| (name.to_string(), text(value))).collect();
        let status = reply.status().as_u16();
        Ok(Reply { status, headers, body: reply.bytes().await.map_err(failed)?.to_vec() })
    }
}

pub(crate) fn github(server: &Server, clock: Clock) -> Github {
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    Github::new("github.com", Arc::new(Direct { url: server.url.clone(), client }), clock)
}

pub(crate) fn clock() -> Clock {
    Clock::stopped_at(START.parse().unwrap())
}

/// A server and a GitHub that asks it.
pub(crate) async fn pair() -> (Server, Github, Clock) {
    let clock = clock();
    let server = Server::start(clock.clone()).await;
    (server.clone(), github(&server, clock.clone()), clock)
}
