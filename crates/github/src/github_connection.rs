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
    /// Sent as JSON, with `POST`.
    pub body: Option<Value>,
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
