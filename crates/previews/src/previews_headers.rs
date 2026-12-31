//! What changes on the way between a browser and a server that believes to be at `localhost`. Pure.

use axum::http::{HeaderMap, HeaderName, HeaderValue, Uri, header};

use crate::{
    previews_door::{COOKIE, others},
    previews_network::Address,
};

const ONLY_FOR_ONE_STEP: [&str; 8] = [
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
];
/// Who asks and through what is nothing that the server needs to know.
const ABOUT_THE_WAY: [&str; 7] = [
    "forwarded",
    "via",
    "x-forwarded-for",
    "x-forwarded-host",
    "x-forwarded-port",
    "x-forwarded-proto",
    "x-real-ip",
];
const CHANGED_TYPES: [&str; 5] = ["text/", "javascript", "json", "xhtml", "x-component"];

/// Where a preview is, for the browser and for the server.
#[derive(Clone, Debug)]
pub(crate) struct Sides {
    pub(crate) own: Address,
    pub(crate) port: u16,
    pub(crate) has_tls: bool,
}

impl Sides {
    pub(crate) fn server(&self) -> String {
        format!("localhost:{}", self.port)
    }

    fn server_origin(&self) -> String {
        format!("{}://{}", if self.has_tls { "https" } else { "http" }, self.server())
    }

    /// Whether an address is the server's own, as it knows itself.
    fn is_server(&self, uri: &Uri) -> bool {
        let default = if uri.scheme_str() == Some("https") { 443 } else { 80 };
        uri.host().is_some_and(|host| ["localhost", "127.0.0.1", "0.0.0.0", "[::1]"].contains(&host))
            && uri.port_u16().unwrap_or(default) == self.port
    }
}

/// `true` if both sides want to go on as a `WebSocket`. Nothing else can take over a connection.
pub(crate) fn is_websocket(headers: &HeaderMap) -> bool {
    headers.get(header::UPGRADE).is_some_and(|value| value.as_bytes().eq_ignore_ascii_case(b"websocket"))
}

pub(crate) fn to_server(headers: &mut HeaderMap, sides: &Sides) {
    let upgrades = is_websocket(headers);
    only_for_one_step(headers);
    let cookies = others(headers);
    headers.remove(header::COOKIE);
    if let (false, Ok(value)) = (cookies.is_empty(), HeaderValue::from_str(&cookies)) {
        headers.insert(header::COOKIE, value);
    }
    for name in ABOUT_THE_WAY {
        headers.remove(name);
    }
    let is_ours = |value: &HeaderValue| {
        let text = value.as_bytes();
        text.windows(8).any(|part| part.eq_ignore_ascii_case(b"huxflux_"))
    };
    if headers.get(header::AUTHORIZATION).is_some_and(is_ours) {
        headers.remove(header::AUTHORIZATION);
    }
    // Vite and others refuse names that they don't know, and check who opens a WebSocket.
    set(headers, header::HOST, &sides.server());
    if headers.contains_key(header::ORIGIN) {
        set(headers, header::ORIGIN, &sides.server_origin());
    }
    let referer = headers.get(header::REFERER).and_then(|value| value.to_str().ok()?.parse::<Uri>().ok());
    if headers.remove(header::REFERER).is_some()
        && let Some(path) = referer.as_ref().and_then(Uri::path_and_query)
    {
        set(headers, header::REFERER, &format!("{}{path}", sides.server_origin()));
    }
    // A compressed text couldn't be changed on the way.
    set(headers, header::ACCEPT_ENCODING, "identity");
    if upgrades {
        upgrade(headers);
    }
}

pub(crate) fn to_browser(headers: &mut HeaderMap, sides: &Sides) {
    let upgrades = is_websocket(headers);
    only_for_one_step(headers);
    if upgrades {
        upgrade(headers);
    }
    let own = sides.own.origin();
    let location = headers.get(header::LOCATION).and_then(|value| value.to_str().ok()?.parse::<Uri>().ok());
    if let Some(uri) = location.filter(|uri| sides.is_server(uri)) {
        let path = uri.path_and_query().map_or("/", |path| path.as_str());
        set(headers, header::LOCATION, &format!("{own}{path}"));
    }
    let allowed = headers.get(header::ACCESS_CONTROL_ALLOW_ORIGIN);
    if allowed.is_some_and(|value| value.as_bytes() == sides.server_origin().as_bytes()) {
        set(headers, header::ACCESS_CONTROL_ALLOW_ORIGIN, &own);
    }
    let cookies: Vec<_> = headers.get_all(header::SET_COOKIE).iter().filter_map(cookie).collect();
    headers.remove(header::SET_COOKIE);
    for value in cookies {
        headers.append(header::SET_COOKIE, value);
    }
    // They would hold for other addresses too, or send the browser away from here.
    for name in ["strict-transport-security", "alt-svc", "public-key-pins"] {
        headers.remove(name);
    }
    protect(headers, &sides.own);
}

/// The browser keeps other websites from showing the preview, and the preview from reaching other services on this
/// computer and in the network. It comes on top of what the server says itself.
pub(crate) fn protect(headers: &mut HeaderMap, own: &Address) {
    let own = own.authority();
    let policy = format!(
        "default-src 'self' ws://{own} https: wss: data: blob: mediastream: 'unsafe-inline' 'unsafe-eval'; \
         form-action 'self' https:; frame-ancestors 'self'"
    );
    if let Ok(policy) = HeaderValue::from_str(&policy) {
        headers.append(header::CONTENT_SECURITY_POLICY, policy);
    }
    // Without encryption, only this tells the preview's own requests from those of others.
    set(headers, header::REFERRER_POLICY, "same-origin");
}

/// Whether the text can have addresses of the server in it that need to be replaced.
pub(crate) fn has_links(headers: &HeaderMap) -> bool {
    let is_plain = headers.get(header::CONTENT_ENCODING).is_none_or(|value| value.as_bytes() == b"identity");
    let kind = headers.get(header::CONTENT_TYPE).and_then(|value| value.to_str().ok()).unwrap_or_default();
    is_plain && CHANGED_TYPES.iter().any(|changed| kind.contains(changed))
}

/// Such as `id=1; Path=/; Domain=localhost; Secure; SameSite=None`, which a browser wouldn't keep here.
fn cookie(value: &HeaderValue) -> Option<HeaderValue> {
    let Ok(text) = value.to_str() else { return None };
    if text.trim_start().starts_with(COOKIE) {
        return None;
    }
    // Their names promise it.
    let has_promise = ["__Secure-", "__Host-"].iter().any(|start| text.trim_start().starts_with(start));
    let mut parts = text.split(';').map(str::trim);
    let mut kept = vec![parts.next()?.to_owned()];
    for part in parts {
        match part.to_ascii_lowercase().replace(' ', "").as_str() {
            "secure" if !has_promise => {}
            "samesite=none" => kept.push("SameSite=Lax".into()),
            lower if lower.starts_with("domain=") => {}
            _ => kept.push(part.to_owned()),
        }
    }
    HeaderValue::from_str(&kept.join("; ")).ok()
}

fn only_for_one_step(headers: &mut HeaderMap) {
    let named: Vec<HeaderName> = headers
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .filter_map(|name| name.trim().parse().ok())
        .collect();
    for name in named {
        headers.remove(name);
    }
    for name in ONLY_FOR_ONE_STEP {
        headers.remove(name);
    }
}

fn upgrade(headers: &mut HeaderMap) {
    set(headers, header::CONNECTION, "upgrade");
    set(headers, header::UPGRADE, "websocket");
}

/// Only for values that can't be wrong.
fn set(headers: &mut HeaderMap, name: HeaderName, value: &str) {
    match HeaderValue::from_str(value) {
        Ok(value) => drop(headers.insert(name, value)),
        Err(_) => drop(headers.remove(name)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sides() -> Sides {
        Sides { own: Address { host: "p1.localhost".into(), port: 5000 }, port: 3000, has_tls: false }
    }

    fn map(headers: &[(&str, &str)]) -> HeaderMap {
        let all = headers.iter().map(|(name, value)| (name.parse().unwrap(), value.parse().unwrap()));
        let mut map = HeaderMap::new();
        for (name, value) in all {
            let name: HeaderName = name;
            map.append(name, value);
        }
        map
    }

    fn sent(headers: &[(&str, &str)]) -> HeaderMap {
        let mut headers = map(headers);
        to_server(&mut headers, &sides());
        headers
    }

    fn answered(headers: &[(&str, &str)]) -> HeaderMap {
        let mut headers = map(headers);
        to_browser(&mut headers, &sides());
        headers
    }

    #[test]
    fn nothing_of_the_hub_reaches_the_server() {
        let headers = sent(&[
            ("host", "p1.localhost:5000"),
            ("cookie", "huxflux_preview_a=key; theirs=1"),
            ("authorization", "Bearer huxflux_client_00"),
            ("x-forwarded-for", "10.0.0.1"),
            ("connection", "keep-alive, x-secret"),
            ("x-secret", "1"),
            ("origin", "http://p1.localhost:5000"),
            ("referer", "http://p1.localhost:5000/a?b=1"),
            ("accept-encoding", "gzip, br"),
            ("x-own", "stays"),
        ]);
        let expected = map(&[
            ("cookie", "theirs=1"),
            ("host", "localhost:3000"),
            ("origin", "http://localhost:3000"),
            ("referer", "http://localhost:3000/a?b=1"),
            ("accept-encoding", "identity"),
            ("x-own", "stays"),
        ]);
        assert_eq!(headers, expected);
        assert_eq!(sent(&[("authorization", "Bearer app")])["authorization"], "Bearer app");
    }

    #[test]
    fn only_a_websocket_can_take_over_the_connection() {
        let ask = |kind| sent(&[("connection", "Upgrade"), ("upgrade", kind)]);
        assert_eq!(
            (&ask("WebSocket")["connection"], &ask("websocket")["upgrade"]),
            (&HeaderValue::from_static("upgrade"), &HeaderValue::from_static("websocket"))
        );
        assert!(!ask("h2c").contains_key("upgrade") && !ask("h2c").contains_key("connection"));
    }

    #[test]
    fn a_redirect_to_itself_stays_in_the_preview() {
        for (from, to) in [
            ("http://localhost:3000/login?a=1", "http://p1.localhost:5000/login?a=1"),
            ("https://127.0.0.1:3000", "http://p1.localhost:5000/"),
            ("/login", "/login"),
            ("http://localhost:4000/", "http://localhost:4000/"),
            ("http://localhost/", "http://localhost/"),
            ("https://example.com/", "https://example.com/"),
        ] {
            assert_eq!(answered(&[("location", from)])["location"], to);
        }
        let mut headers = map(&[("location", "http://localhost/a")]);
        to_browser(&mut headers, &Sides { port: 80, ..sides() });
        assert_eq!(headers["location"], "http://p1.localhost:5000/a");
    }

    #[test]
    fn cookies_of_the_server_work_here_and_can_not_replace_ours() {
        let headers = answered(&[
            ("set-cookie", "id=1; Path=/; Domain=localhost; Secure; SameSite = None; HttpOnly"),
            ("set-cookie", "__Host-id=1; Path=/; Secure"),
            ("set-cookie", "huxflux_preview_a=stolen"),
        ]);
        let cookies: Vec<_> = headers.get_all("set-cookie").iter().collect();
        assert_eq!(cookies, ["id=1; Path=/; SameSite=Lax; HttpOnly", "__Host-id=1; Path=/; Secure"]);
    }

    #[test]
    fn a_page_gets_our_rules_on_top_of_its_own() {
        let headers = answered(&[
            ("content-security-policy", "default-src *"),
            ("referrer-policy", "unsafe-url"),
            ("strict-transport-security", "max-age=1"),
            ("access-control-allow-origin", "http://localhost:3000"),
        ]);
        let policies: Vec<_> = headers.get_all("content-security-policy").iter().collect();
        assert_eq!(policies.len(), 2);
        let ours = policies[1].to_str().unwrap();
        assert!(ours.contains("frame-ancestors 'self'") && !ours.contains("http:"), "{ours}");
        assert_eq!(headers["referrer-policy"], "same-origin");
        assert!(!headers.contains_key("strict-transport-security"));
        assert_eq!(headers["access-control-allow-origin"], "http://p1.localhost:5000");
    }

    #[test]
    fn only_plain_texts_are_changed() {
        assert!(has_links(&map(&[("content-type", "text/html; charset=utf-8")])));
        assert!(has_links(&map(&[("content-type", "application/javascript")])));
        for other in [
            &[][..],
            &[("content-type", "video/mp4")],
            &[("content-type", "text/html"), ("content-encoding", "gzip")],
        ] {
            assert!(!has_links(&map(other)), "{other:?}");
        }
    }
}
