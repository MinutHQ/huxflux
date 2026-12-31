//! What a page that an agent made may do, wherever it is shown. `sandbox` gives it an origin that nobody else has,
//! without storage. An outer page of ours decides where its frame may go.

use axum::http::{HeaderMap, HeaderName, HeaderValue, header};
use huxflux_commonartifacts::PackedFile;
use huxflux_kernel::{Error, Result};

/// What the page never gets, whatever the browser would otherwise ask the user.
const NO_DEVICES: &str = "accelerometer=(), bluetooth=(), camera=(), clipboard-read=(), clipboard-write=(), \
                          display-capture=(), geolocation=(), gyroscope=(), hid=(), local-fonts=(), \
                          magnetometer=(), microphone=(), midi=(), payment=(), \
                          publickey-credentials-get=(), screen-wake-lock=(), serial=(), usb=()";

/// `own` is the folder with the files of this version, as policies write it.
pub(crate) fn outer_headers(own: &str) -> Result<HeaderMap> {
    headers(&format!(
        "default-src 'none'; style-src 'unsafe-inline'; frame-src {own}; base-uri 'none'; form-action 'none'; \
         sandbox allow-scripts"
    ))
}

pub(crate) fn outer_page(entry: &str) -> String {
    format!(
        "<!doctype html><title>Artifact</title><style>html,body,iframe{{margin:0;border:0;padding:0;width:100%;\
         height:100%;display:block}}</style><iframe sandbox=\"allow-scripts\" src=\"c/{}\"></iframe>",
        encoded(entry)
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
    use super::*;

    #[test]
    fn a_name_can_not_leave_its_attribute() {
        assert_eq!(encoded("a/b c.html"), "a/b%20c.html");
        assert_eq!(encoded("\"><script>é"), "%22%3E%3Cscript%3E%C3%A9");
    }
}
