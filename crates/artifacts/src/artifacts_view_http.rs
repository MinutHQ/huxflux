//! Shows a page that an agent made at an address of the hub.

use axum::{
    Extension, Router,
    extract::{Path, Request, State},
    http::{HeaderMap, HeaderValue, header},
    response::{Html, IntoResponse, Response},
    routing::get,
};
use huxflux_access::clients;
use huxflux_commonartifacts::Manifest;
use huxflux_files::Files;
use huxflux_kernel::{Error, Result};
use huxflux_web::{Failed, Web};
use jiff::Timestamp;

use crate::{
    artifacts_policy::{outer_headers, outer_page, page_headers, typed},
    artifacts_queries::manifest,
    artifacts_view::{View, Views, ended},
};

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
    let mut response = Html(outer_page(&manifest)).into_response();
    response.headers_mut().extend(outer_headers(&own, &manifest)?);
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
    response.headers_mut().extend(page_headers(&own)?);
    Ok(response)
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
}
