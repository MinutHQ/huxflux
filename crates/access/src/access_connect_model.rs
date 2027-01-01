//! How another system connects by itself: it asks, the user allows it in an app, and it gets tokens. Pure.

use huxflux_kernel::{ConnectRequestId, ConnectionId, Error, FileHash};
use serde::Serialize;
use url::Url;
use utoipa::ToSchema;

/// The user has an app at hand.
pub(crate) const TO_ALLOW_MS: i64 = 5 * 60 * 1000;
/// Programs do this at once.
pub(crate) const TO_FETCH_MS: i64 = 60 * 1000;
pub const ACCESS_TOKEN_MS: i64 = 60 * 60 * 1000;
/// Without any use.
pub(crate) const REFRESH_TOKEN_MS: i64 = 90 * 24 * 60 * 60 * 1000;
/// Strangers can ask too, and can't fill the list of the user.
pub(crate) const MOST_REQUESTS: i64 = 5;

/// Another system asks whether it may start chats and work here. Show `address` and `returns_to`, because anybody can
/// use any name and picture.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct ConnectRequest {
    pub id: ConnectRequestId,
    /// What it calls itself. The user can choose another name and picture.
    pub name: String,
    /// Load it from `/v1/files/{hash}`.
    pub picture: Option<FileHash>,
    /// Where the system proved that it is at home, such as `agents.example.com`. Missing if nobody checked who it is.
    pub address: Option<String>,
    /// The host that gets the access, such as `agents.example.com`, or `localhost` for a program on the computer with
    /// the browser.
    pub returns_to: String,
    pub asked_at_ms: i64,
    pub ends_at_ms: i64,
}

/// What a system sent, already checked against what is known about it.
#[derive(Clone, Debug)]
pub struct NewConnectRequest {
    /// How the system calls itself in the protocol.
    pub client: String,
    pub address: Option<String>,
    pub name: String,
    pub picture: Option<FileHash>,
    /// Where the browser goes in the end.
    pub redirect: Url,
    pub state: Option<String>,
    /// SHA-256 in hex of a secret that only the system has.
    pub challenge: String,
    /// The address here that the access is for.
    pub audience: String,
}

/// What the page in the browser shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnectPage {
    /// The code is for the user, who enters it in an app.
    Waiting {
        request: ConnectRequest,
        code: String,
    },
    Allowed,
    /// The browser can go back with this.
    Declined(Url),
    /// Too late, or the browser went back already.
    Over,
}

/// For a system that the user allowed. Shown only this once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tokens {
    pub connection: ConnectionId,
    pub access: String,
    pub refresh: String,
}

pub(crate) struct Waiting {
    pub(crate) request: ConnectRequest,
    pub(crate) client: String,
    pub(crate) code: String,
    pub(crate) redirect: Url,
    pub(crate) state: Option<String>,
    pub(crate) challenge: String,
    pub(crate) audience: String,
    pub(crate) is_declined: bool,
    pub(crate) connection: Option<ConnectionId>,
    /// The browser has gone back.
    pub(crate) is_given: bool,
    /// The system has its tokens.
    pub(crate) is_used: bool,
}

pub(crate) struct SignIn {
    pub(crate) connection: ConnectionId,
    pub(crate) client: String,
    pub(crate) audience: String,
    pub(crate) refresh_hash: String,
    pub(crate) refresh_ends_at_ms: i64,
}

impl Waiting {
    /// The user hasn't decided.
    pub(crate) fn is_open(&self) -> bool {
        !self.is_declined && self.connection.is_none()
    }

    pub(crate) fn waits(&self, now_ms: i64) -> bool {
        self.is_open() && now_ms < self.request.ends_at_ms
    }

    /// Where the browser goes, with who says so. The system checks that it asked the same one (RFC 9207).
    pub(crate) fn back(&self, name: &str, value: &str) -> Url {
        let mut back = self.redirect.clone();
        let mut answer = back.query_pairs_mut();
        answer.append_pair(name, value).append_pair("iss", &origin_of(&self.audience));
        if let Some(state) = &self.state {
            answer.append_pair("state", state);
        }
        drop(answer);
        back
    }
}

fn origin_of(audience: &str) -> String {
    Url::parse(audience).map_or_else(|_| audience.into(), |url| url.origin().ascii_serialization())
}

/// Whether a token for `audience` opens this address. Compares whole parts of the path.
pub(crate) fn is_for(audience: &str, address: &str) -> bool {
    address.strip_prefix(audience).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

pub(crate) fn connect_request_not_found() -> Error {
    Error::not_found("connect_request_not_found", "This doesn't wait for you any more.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_token_opens_only_what_it_is_for() {
        for (audience, address, expected) in [
            ("https://hub.example/mcp", "https://hub.example/mcp", true),
            ("https://hub.example/a2a", "https://hub.example/a2a/tasks", true),
            ("https://hub.example", "https://hub.example/mcp", true),
            ("https://hub.example/mcp", "https://hub.example/a2a/tasks", false),
            ("https://hub.example/mcp", "https://hub.example/mcp2", false),
            ("https://hub.example", "https://hub.example.evil.dev/mcp", false),
            ("https://hub.example", "https://hub.example:8443/mcp", false),
            ("https://hub.example", "http://hub.example/mcp", false),
        ] {
            assert_eq!(is_for(audience, address), expected, "{audience} {address}");
        }
    }
}
