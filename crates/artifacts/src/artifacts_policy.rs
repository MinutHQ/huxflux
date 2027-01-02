//! What a page that an agent made may do, wherever it is shown. `sandbox` gives it an origin that nobody else has,
//! without storage. An outer page of ours decides where its frame may go.

use axum::http::{HeaderMap, HeaderName, HeaderValue, header};
use huxflux_commonartifacts::{Manifest, PackedFile};
use huxflux_kernel::{Error, Result};

/// What the page never gets, whatever the browser would otherwise ask the user.
const NO_DEVICES: &str = "accelerometer=(), bluetooth=(), camera=(), clipboard-read=(), clipboard-write=(), \
                          display-capture=(), geolocation=(), gyroscope=(), hid=(), local-fonts=(), \
                          magnetometer=(), microphone=(), midi=(), payment=(), \
                          publickey-credentials-get=(), screen-wake-lock=(), serial=(), usb=()";

/// Lets a page that saves records talk to the app around both frames, and to nobody else. The app decides.
const RELAY: &str = "addEventListener('message',e=>{let p=document.querySelector('iframe').contentWindow,m=e.data;\
                     if(parent===window||!m||m.jsonrpc!=='2.0')return;\
                     if(e.source===p){if(String(m.method).startsWith('artifacts/'))parent.postMessage(m,'*')}\
                     else if(e.source===parent)p.postMessage(m,'*')})";

const RELAY_HASH: &str = "36HFkgyDwjWv4abP/NvgaCG3opnVrfhgxpSASg7eUaQ=";

/// The outer page in a browser.
pub(crate) fn outer_page(own: &str, manifest: &Manifest) -> Result<(String, HeaderMap)> {
    if manifest.data.is_none() {
        return Ok((outer_html(manifest, ""), outer_headers(own, None)?));
    }
    // Exactly this script, and only for pages that need it.
    let headers = outer_headers(own, Some(&format!("script-src 'sha256-{RELAY_HASH}'")))?;
    Ok((outer_html(manifest, &format!("<script>{RELAY}</script>")), headers))
}

/// `own` is the folder with the files of this version, as policies write it. `rules` are for our own script.
pub(crate) fn outer_headers(own: &str, rules: Option<&str>) -> Result<HeaderMap> {
    let rules = rules.map(|rules| format!("{rules}; ")).unwrap_or_default();
    headers(&format!(
        "default-src 'none'; {rules}style-src 'unsafe-inline'; frame-src {own}; base-uri 'none'; \
         form-action 'none'; sandbox allow-scripts"
    ))
}

pub(crate) fn outer_html(manifest: &Manifest, scripts: &str) -> String {
    format!(
        "<!doctype html><title>Artifact</title><style>html,body,iframe{{margin:0;border:0;padding:0;width:100%;\
         height:100%;display:block}}</style><iframe sandbox=\"allow-scripts\" src=\"c/{}\"></iframe>{scripts}",
        encoded(&manifest.entry)
    )
}

/// For every file: the page may use its own files and what it makes itself, and nothing else.
pub(crate) fn page_headers(own: &str) -> Result<HeaderMap> {
    let some = format!("data: blob: {own}");
    let mut headers = headers(&format!(
        "default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval' {some}; style-src 'unsafe-inline' {some}; \
         img-src {some}; font-src {some}; media-src {some}; connect-src {some}; worker-src {some}; \
         base-uri 'none'; form-action 'none'; webrtc 'block'; sandbox allow-scripts"
    ))?;
    // The only thing that stops WebRTC. Not on the outer page: Chrome 153 then crashes when the inner one uses WebRTC.
    let hosts = HeaderValue::from_static("(response-origin)");
    headers.insert(HeaderName::from_static("connection-allowlist"), hosts);
    Ok(headers)
}

fn headers(policy: &str) -> Result<HeaderMap> {
    let policy = HeaderValue::from_str(policy).map_err(Error::internal)?;
    let mut headers = HeaderMap::from_iter([(header::CONTENT_SECURITY_POLICY, policy)]);
    for (name, value) in [
        ("permissions-policy", NO_DEVICES),
        ("x-content-type-options", "nosniff"),
        ("x-dns-prefetch-control", "off"),
        ("referrer-policy", "no-referrer"),
        ("cache-control", "no-store"),
        // The page has no origin, so scripts and fonts of its own count as someone else's.
        ("access-control-allow-origin", "*"),
    ] {
        headers.insert(HeaderName::from_static(name), HeaderValue::from_static(value));
    }
    Ok(headers)
}

pub(crate) fn typed(file: &PackedFile) -> String {
    let is_text = file.media_type.starts_with("text/")
        || matches!(file.media_type.as_str(), "image/svg+xml" | "application/json" | "application/xml");
    // It can come from another system. A browser doesn't guess, because of `nosniff`.
    if HeaderValue::from_str(&file.media_type).is_err() {
        return "application/octet-stream".into();
    }
    if is_text { format!("{}; charset=utf-8", file.media_type) } else { file.media_type.clone() }
}

/// As part of an address, which then needs no escaping in HTML.
fn encoded(path: &str) -> String {
    let letter = |byte: u8| match byte {
        b'-' | b'.' | b'_' | b'~' | b'/' => char::from(byte).to_string(),
        _ if byte.is_ascii_alphanumeric() => char::from(byte).to_string(),
        _ => format!("%{byte:02X}"),
    };
    path.bytes().map(letter).collect()
}

#[cfg(test)]
mod tests {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use huxflux_kernel::FileHash;

    use super::*;

    #[test]
    fn only_a_page_that_saves_something_gets_our_script() {
        let hash = STANDARD.decode(RELAY_HASH).unwrap();
        let hex = hash.iter().fold(String::new(), |hex, byte| format!("{hex}{byte:02x}"));
        assert_eq!(hex, FileHash::of(RELAY.as_bytes()).to_string());
        let with = |data: &str| {
            let json = format!(
                r#"{{"format":1,"kind":"html","title":"a","entry":"a","text":"a"{data},
                "files":[{{"path":"a","type":"text/html","size":1,"sha256":"{}"}}]}}"#,
                "a".repeat(64)
            );
            let (manifest, _) = Manifest::receive(&json).unwrap();
            let (html, headers) = outer_page("h/c/", &manifest).unwrap();
            let policy = headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
            (html.contains("<script"), policy.contains("script-src"))
        };
        assert_eq!(with(""), (false, false));
        assert_eq!(with(r#","data":{"votes":{}}"#), (true, true));
    }

    #[test]
    fn a_strange_type_does_not_break_the_answer() {
        let typed = |media_type: &str| {
            typed(&PackedFile {
                path: "a".into(),
                media_type: media_type.into(),
                size: 1,
                sha256: String::new(),
            })
        };
        assert_eq!(typed("text/html"), "text/html; charset=utf-8");
        assert_eq!(typed("text/html\r\nx: y"), "application/octet-stream");
    }

    #[test]
    fn a_name_can_not_leave_its_attribute() {
        assert_eq!(encoded("a/b c.html"), "a/b%20c.html");
        assert_eq!(encoded("\"><script>é"), "%22%3E%3Cscript%3E%C3%A9");
    }
}
