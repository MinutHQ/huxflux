//! Where somebody came to this hub. The hub doesn't know its own addresses, because a proxy or relay can be in front.

use axum::http::{
    HeaderMap, HeaderValue,
    header::{AUTHORIZATION, HOST},
    uri::Authority,
};
use huxflux_kernel::{Result, is_protected};
use url::Url;

use crate::access_http::bearer;

/// All that a system can ask for. What it may do are the rights that the user chose.
pub const SCOPE: &str = "work";

/// What a caller showed, and where.
pub struct Visit {
    pub(crate) token: String,
    pub(crate) address: String,
}

impl Visit {
    pub fn new(headers: &HeaderMap, path: &str) -> Result<Self> {
        Ok(Self { token: bearer(headers)?.to_owned(), address: format!("{}{path}", origin(headers)) })
    }
}

/// Such as `https://hub.example.com`.
pub fn origin(headers: &HeaderMap) -> String {
    let text = |name: &str| headers.get(name)?.to_str().ok();
    let host = text(HOST.as_str()).and_then(|host| host.parse::<Authority>().ok());
    let host = host.map_or_else(|| "localhost".to_owned(), |host| host.to_string());
    let scheme = if text("x-forwarded-proto") == Some("https") { "https" } else { "http" };
    let usual = Url::parse(&format!("{scheme}://{host}")).map(|url| url.origin().ascii_serialization());
    usual.unwrap_or_else(|_| format!("{scheme}://{host}"))
}

/// For `WWW-Authenticate`: how a system can sign in to what is at `path`. Tokens never go where others can read them.
pub fn challenge(headers: &HeaderMap, path: &str) -> HeaderValue {
    let origin = origin(headers);
    let can_sign_in = Url::parse(&origin).is_ok_and(|origin| is_protected(&origin));
    let error = if headers.contains_key(AUTHORIZATION) { "error=\"invalid_token\", " } else { "" };
    let place = path.split('/').nth(1).unwrap_or_default();
    let text = format!(
        "Bearer {error}resource_metadata=\"{origin}/.well-known/oauth-protected-resource/{place}\", scope=\"{SCOPE}\""
    );
    let text = HeaderValue::from_str(&text).ok().filter(|_| can_sign_in);
    text.unwrap_or(HeaderValue::from_static("Bearer"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_address_is_where_the_caller_came_from() {
        let mut headers = HeaderMap::new();
        assert_eq!(origin(&headers), "http://localhost");
        headers.insert(HOST, HeaderValue::from_static("Hub.example.com:8443"));
        assert_eq!(origin(&headers), "http://hub.example.com:8443");
        assert_eq!(challenge(&headers, "/mcp"), "Bearer", "others could read the tokens");
        headers.insert("x-forwarded-proto", HeaderValue::from_static("https"));
        assert_eq!(origin(&headers), "https://hub.example.com:8443");
        headers.insert(HOST, HeaderValue::from_static("hub.example.com:443"));
        assert_eq!(origin(&headers), "https://hub.example.com");
        let how = "Bearer resource_metadata=\"https://hub.example.com/.well-known/oauth-protected-resource/a2a\", \
                   scope=\"work\"";
        assert_eq!(challenge(&headers, "/a2a/tasks"), how);
        headers.insert(HOST, HeaderValue::from_static("a/b?c"));
        assert_eq!(origin(&headers), "https://localhost");
    }
}
