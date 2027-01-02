//! The outer page in an app's own web view. Nothing of the app is around it there, so our script asks the app with
//! requests that the app answers like those for files.

use std::collections::BTreeMap;

use axum::http::HeaderMap;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use huxflux_commonartifacts::Manifest;
use huxflux_kernel::{Result, Token};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::artifacts_policy::{outer_headers, outer_html};

/// Made from the TypeScript package, so that there is one place that answers pages.
const SCRIPT: &str = include_str!("outer.js");

pub(crate) struct Outer {
    pub(crate) html: String,
    pub(crate) headers: HeaderMap,
    /// What the addresses start with at which the page asks the app. Only if it saves something.
    pub(crate) ask: Option<String>,
}

/// As policies name a script.
fn hash_of(script: &str) -> String {
    STANDARD.encode(Sha256::digest(script))
}

/// `agreed` is whether the user has let this artifact save something before.
pub(crate) fn outer(address: &str, folder: &str, manifest: &Manifest, agreed: bool) -> Result<Outer> {
    let Some(data) = &manifest.data else {
        let headers = outer_headers(folder, None)?;
        return Ok(Outer { html: outer_html(manifest, ""), headers, ask: None });
    };
    // The page inside knows the address, so this is another secret.
    let secret: String = Token::generate("ask")?.hash().chars().take(32).collect();
    let ask = format!("{address}ask/{secret}/");
    let collections: Vec<_> = data.keys().collect();
    let opened = json!({ "ask": ask, "collections": collections, "agreed": agreed });
    let opened = opened.to_string().replace('<', "\\u003c");
    let scripts = format!("<script type=\"application/json\">{opened}</script><script>{SCRIPT}</script>");
    let rules = format!("script-src 'sha256-{}'; connect-src {ask}", hash_of(SCRIPT));
    let headers = outer_headers(folder, Some(&rules))?;
    Ok(Outer { html: outer_html(manifest, &scripts), headers, ask: Some(ask) })
}

/// For the app's answers to what the page asks.
pub(crate) fn answer_headers() -> BTreeMap<&'static str, &'static str> {
    BTreeMap::from([
        ("content-type", "application/json"),
        ("cache-control", "no-store"),
        ("x-content-type-options", "nosniff"),
        // The outer page has no origin either. Only it knows the address.
        ("access-control-allow-origin", "*"),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(data: &str) -> Outer {
        let json = format!(
            r#"{{"format":1,"kind":"html","title":"a","entry":"a","text":"a"{data},
            "files":[{{"path":"a","type":"text/html","size":1,"sha256":"{}"}}]}}"#,
            "a".repeat(64)
        );
        outer("x://h/", "x://h/c/", &Manifest::receive(&json).unwrap().0, false).unwrap()
    }

    fn policy(outer: &Outer) -> &str {
        outer.headers["content-security-policy"].to_str().unwrap()
    }

    #[test]
    fn only_a_page_that_saves_something_can_ask_the_app() {
        let plain = with("");
        assert!(plain.ask.is_none() && !plain.html.contains("<script"));
        assert!(!policy(&plain).contains("script-src") && !policy(&plain).contains("connect-src"));
        let (one, other) = (with(r#","data":{"votes":{}}"#), with(r#","data":{"votes":{}}"#));
        assert_ne!(one.ask, other.ask, "nobody can guess it");
        let ask = one.ask.as_ref().unwrap();
        assert!(ask.starts_with("x://h/ask/") && !ask.starts_with("x://h/c/"));
        assert!(policy(&one).contains(&format!("connect-src {ask};")), "{}", policy(&one));
        assert!(one.html.contains(&format!("\"ask\":\"{ask}\"")) && one.html.contains("[\"votes\"]"));
    }

    #[test]
    fn exactly_our_script_runs() {
        let outer = with(r#","data":{"votes":{}}"#);
        let script = outer.html.rsplit_once("<script>").unwrap().1.strip_suffix("</script>").unwrap();
        let hash = hash_of(script);
        assert!(policy(&outer).contains(&format!("script-src 'sha256-{hash}';")));
        assert!(!SCRIPT.contains("</") && !SCRIPT.contains("<!--"));
    }
}
