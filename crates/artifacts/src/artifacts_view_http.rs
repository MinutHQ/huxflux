//! Shows a page that an agent made, in a frame of an outer page of ours. `sandbox` gives both an origin that nobody
//! else has, without storage. The outer page decides which addresses the frame may go to.

use axum::{
    Extension, Router,
    extract::{Path, Request, State},
    http::{HeaderMap, HeaderName, HeaderValue, header},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use huxflux_access::clients;
use huxflux_files::Files;
use huxflux_kernel::{Error, Result};
use huxflux_openartifacts::{Manifest, PackedFile};
use huxflux_web::{Failed, Web};
use jiff::Timestamp;

use crate::{
    artifacts_queries::manifest,
    artifacts_view::{View, Views, ended},
};

/// What the page never gets, whatever the browser would otherwise ask the user.
const NO_DEVICES: &str = "accelerometer=(), bluetooth=(), camera=(), clipboard-read=(), clipboard-write=(), \
                          display-capture=(), geolocation=(), gyroscope=(), hid=(), local-fonts=(), \
                          magnetometer=(), microphone=(), midi=(), payment=(), \
                          publickey-credentials-get=(), screen-wake-lock=(), serial=(), usb=()";

/// These need no token, because a browser can't send one. They need an `Extension` with `Views` and one with `Files`.
pub fn view_routes() -> Router<Web> {
    Router::new().route("/view/{secret}/", get(show)).route("/view/{secret}/c/{*path}", get(content))
}

/// Ends with the client that asked for it and with the artifact.
async fn opened(web: &Web, views: &Views, secret: &str) -> Result<Manifest> {
    let View { artifact, version, client, .. } = views.get(secret, Timestamp::now().as_millisecond())?;
    let read = web.store.read(move |connection| {
        if !clients(connection)?.iter().any(|known| known.id.to_string() == client) {
            return Err(ended());
        }
        manifest(connection, artifact, version)
    });
    Ok(read.await?.0)
}

async fn show(
    State(web): State<Web>,
    Extension(views): Extension<Views>,
    Path(secret): Path<String>,
    headers: HeaderMap,
) -> Result<Response, Failed> {
    let manifest = opened(&web, &views, &secret).await?;
    let own = own_place(&headers, &secret)?;
    let policy = format!(
        "default-src 'none'; style-src 'unsafe-inline'; frame-src {own}; base-uri 'none'; form-action 'none'; \
         sandbox allow-scripts"
    );
    let page = format!(
        "<!doctype html><title>Artifact</title><style>html,body,iframe{{margin:0;border:0;padding:0;width:100%;\
         height:100%;display:block}}</style><iframe sandbox=\"allow-scripts\" src=\"c/{}\"></iframe>",
        encoded(&manifest.entry)
    );
    let mut response = Html(page).into_response();
    protect(response.headers_mut(), &policy)?;
    Ok(response)
}

async fn content(
    State(web): State<Web>,
    Extension(views): Extension<Views>,
    Extension(files): Extension<Files>,
    Path((secret, path)): Path<(String, String)>,
    request: Request,
) -> Result<Response, Failed> {
    let manifest = opened(&web, &views, &secret).await?;
    let own = own_place(request.headers(), &secret)?;
    let missing = || Error::not_found("file_missing", "The artifact has no such file.");
    let file = manifest.file(&path).ok_or_else(missing)?;
    let hash = file.sha256.parse().map_err(Error::internal)?;
    let mut response = files.content(hash, request).await?;
    let media_type = HeaderValue::from_str(&typed(file)).map_err(Error::internal)?;
    response.headers_mut().insert(header::CONTENT_TYPE, media_type);
    protect(response.headers_mut(), &page_policy(&own))?;
    // The only thing that stops WebRTC. Not on the outer page: Chrome 153 then crashes when the inner one uses WebRTC.
    let hosts = HeaderValue::from_static("(response-origin)");
    response.headers_mut().insert(HeaderName::from_static("connection-allowlist"), hosts);
    Ok(response)
}

/// The page may use its own files and what it makes itself, and nothing else.
fn page_policy(own: &str) -> String {
    let some = format!("data: blob: {own}");
    format!(
        "default-src 'none'; script-src 'unsafe-inline' 'unsafe-eval' {some}; style-src 'unsafe-inline' {some}; \
         img-src {some}; font-src {some}; media-src {some}; connect-src {some}; worker-src {some}; \
         base-uri 'none'; form-action 'none'; webrtc 'block'; sandbox allow-scripts"
    )
}

/// The policy names this one folder. The rest of the hub has the same address, so `'self'` would open all of it.
fn own_place(headers: &HeaderMap, secret: &str) -> Result<String> {
    let host = headers.get(header::HOST).and_then(|host| host.to_str().ok()).unwrap_or_default();
    // Also keeps anything out that would end this part of the policy.
    let is_plain = |letter: u8| letter.is_ascii_alphanumeric() || matches!(letter, b'.' | b'-');
    let (name, port) = host.split_once(':').unwrap_or((host, "0"));
    if name.is_empty() || !name.bytes().all(is_plain) || port.parse::<u16>().is_err() {
        let text =
            "A page can't be shown safely at this address. Open the hub by name or by an IPv4 address.";
        return Err(Error::invalid("address_unsupported", text));
    }
    Ok(format!("{host}/view/{secret}/c/"))
}

fn protect(headers: &mut HeaderMap, policy: &str) -> Result<()> {
    headers.insert(header::CONTENT_SECURITY_POLICY, HeaderValue::from_str(policy).map_err(Error::internal)?);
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
    Ok(())
}

fn typed(file: &PackedFile) -> String {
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
    fn an_address_can_not_add_to_the_policy() {
        let place = |host: &'static str| {
            let headers = HeaderMap::from_iter([(header::HOST, HeaderValue::from_static(host))]);
            own_place(&headers, "s").map_err(|error| error.code())
        };
        assert_eq!(place("127.0.0.1:4000"), Ok("127.0.0.1:4000/view/s/c/".into()));
        assert_eq!(place("hub.example"), Ok("hub.example/view/s/c/".into()));
        for wrong in ["", "[::1]:4000", "a b", "a;script-src *", "a:1/x", "*", "a:", "a:99999", "a,b"] {
            assert_eq!(place(wrong), Err("address_unsupported"), "{wrong}");
        }
        assert!(own_place(&HeaderMap::new(), "s").is_err());
    }

    #[test]
    fn a_name_can_not_leave_its_attribute() {
        assert_eq!(encoded("a/b c.html"), "a/b%20c.html");
        assert_eq!(encoded("\"><script>é"), "%22%3E%3Cscript%3E%C3%A9");
    }
}
