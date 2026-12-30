//! Passes calls of the hub's tools on, and nothing else of the hub's API.

use std::{fmt::Write, io, sync::Arc, time::Duration};

use reqwest::{Client, header::HeaderMap};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    time::timeout,
};
use url::Url;

use crate::{
    sandbox_door::{Answers, Stream},
    sandbox_proxy::read_head,
};

/// The hub accepts no more than this either.
const MAX_REQUEST: usize = 2 * 1024 * 1024;
const PATIENCE: Duration = Duration::from_secs(100);
/// Of a request and of its answer. The rest is about the connection.
const PASSED_ON: [&str; 5] =
    ["accept", "authorization", "content-type", "mcp-protocol-version", "mcp-session-id"];

/// Where the hub's tools are.
#[derive(Clone, Debug)]
pub struct ToolsAddress {
    pub url: Url,
    pub http: Client,
}

impl Answers for ToolsAddress {
    async fn answer(self: Arc<Self>, mut stream: Box<dyn Stream>) {
        let answer = match timeout(PATIENCE, self.pass_on(&mut stream)).await {
            Ok(Ok(answer)) => answer,
            Ok(Err(status)) => empty(status),
            Err(_) => empty("504 Gateway Timeout"),
        };
        // Fails if the program is gone, and then nobody waits for it.
        stream.write_all(&answer).await.ok();
        stream.shutdown().await.ok();
    }
}

fn empty(status: &str) -> Vec<u8> {
    format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into()
}

impl ToolsAddress {
    /// For a program that reaches this at a port of its own.
    pub(crate) fn seen_at(&self, port: u16) -> String {
        format!("http://127.0.0.1:{port}{}", self.url.path())
    }

    async fn pass_on(&self, stream: &mut Box<dyn Stream>) -> Result<Vec<u8>, &'static str> {
        let bad = "400 Bad Request";
        let (head, mut body) = read_head(stream).await.map_err(|_| bad)?.ok_or(bad)?;
        let (first, fields) = head.split_once("\r\n").ok_or(bad)?;
        let mut words = first.split(' ');
        let (method, path) = (words.next().unwrap_or_default(), words.next().unwrap_or_default());
        if path != self.url.path() {
            return Err("404 Not Found");
        }
        if method != "POST" {
            return Err("405 Method Not Allowed");
        }
        let mut post = self.http.post(self.url.clone());
        let mut length = None;
        for (name, value) in fields.lines().filter_map(|field| field.split_once(':')) {
            let (name, value) = (name.to_ascii_lowercase(), value.trim());
            if name == "content-length" {
                length = value.parse::<usize>().ok();
            } else if PASSED_ON.contains(&name.as_str()) {
                post = post.header(name, value);
            }
        }
        let length = length.ok_or("411 Length Required")?;
        if length > MAX_REQUEST {
            return Err("413 Content Too Large");
        }
        if let Some(missing) = length.checked_sub(body.len()) {
            let mut rest = vec![0; missing];
            stream.read_exact(&mut rest).await.map_err(|_: io::Error| bad)?;
            body.append(&mut rest);
        }
        body.truncate(length);
        let gone = "502 Bad Gateway";
        let response = post.body(body).send().await.map_err(|_| gone)?;
        let mut answer = format!("HTTP/1.1 {}\r\n", response.status());
        described(response.headers(), &mut answer);
        let content = response.bytes().await.map_err(|_| gone)?;
        write!(answer, "content-length: {}\r\nconnection: close\r\n\r\n", content.len()).ok();
        Ok([answer.as_bytes(), &content].concat())
    }
}

fn described(headers: &HeaderMap, answer: &mut String) {
    for name in PASSED_ON {
        if let Some(value) = headers.get(name).and_then(|value| value.to_str().ok()) {
            write!(answer, "{name}: {value}\r\n").ok();
        }
    }
}
