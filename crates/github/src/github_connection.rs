use std::collections::BTreeMap;

use huxflux_pulls::HostError;
use serde_json::Value;

/// A way to reach GitHub, signed in as someone.
#[async_trait::async_trait]
pub trait Connection: Send + Sync + 'static {
    /// Every status is a reply. An error means that there was none.
    async fn send(&self, ask: Ask) -> Result<Reply, HostError>;
}

#[derive(Clone, Debug, PartialEq)]
pub struct Ask {
    /// Without a `/` at the start.
    pub path: String,
    /// The version that is already known. GitHub answers 304 for free if it is still the newest.
    pub known: Option<String>,
    /// Sent as JSON.
    pub body: Option<Value>,
    pub method: Method,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Method {
    #[default]
    Get,
    Post,
    Put,
}

impl Method {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
        }
    }
}

impl Ask {
    pub(crate) fn get(path: String) -> Self {
        Self { path, known: None, body: None, method: Method::Get }
    }

    pub(crate) fn post(path: String, body: Value) -> Self {
        Self { path, known: None, body: Some(body), method: Method::Post }
    }

    pub(crate) fn put(path: String, body: Value) -> Self {
        Self { method: Method::Put, ..Self::post(path, body) }
    }
}

#[derive(Clone, Debug)]
pub struct Reply {
    pub status: u16,
    /// Names are in lower case.
    pub headers: BTreeMap<String, String>,
    pub body: Vec<u8>,
}

impl Reply {
    pub(crate) fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).map(String::as_str)
    }

    pub(crate) fn number(&self, name: &str) -> Option<i64> {
        self.header(name)?.parse().ok()
    }
}
