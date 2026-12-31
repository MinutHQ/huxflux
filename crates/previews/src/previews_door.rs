//! Which requests a preview takes. Pure. A browser sends them for every website, not only for the preview's own pages.

use axum::http::{HeaderMap, Method, Uri, header, request::Parts};

use crate::previews_network::Address;

/// Every cookie of ours begins with it.
pub(crate) const COOKIE: &str = "huxflux_preview_";
/// Nothing of the server can be reached below it.
pub(crate) const OPEN: &str = "/__huxflux/open";

/// Another name that leads here is an attack, or a mistake.
pub(crate) fn is_for(address: &Address, parts: &Parts) -> bool {
    let authority = address.authority();
    let is_own = |text: &str| text.eq_ignore_ascii_case(&authority);
    let mut hosts = parts.headers.get_all(header::HOST).iter();
    let (Some(host), None) = (hosts.next(), hosts.next()) else { return false };
    host.to_str().is_ok_and(is_own) && parts.uri.authority().is_none_or(|other| is_own(other.as_str()))
}

/// Whether the preview's own page sent it, or the user went there. Other websites, and other previews at the same IP
/// address, can make a browser send its cookie too.
pub(crate) fn is_from_itself(address: &Address, Parts { method, headers, .. }: &Parts) -> bool {
    let text = |name| headers.get(name).map(|value: &header::HeaderValue| value.to_str().unwrap_or("?"));
    let is_reading = matches!(*method, Method::GET | Method::HEAD);
    if let Some(origin) = text("origin") {
        return origin.eq_ignore_ascii_case(&address.origin());
    }
    if let Some(site) = text("sec-fetch-site") {
        let went_there = is_reading
            && text("sec-fetch-mode") == Some("navigate")
            && text("sec-fetch-dest") == Some("document");
        return matches!(site, "same-origin" | "none") || went_there;
    }
    // Browsers leave that out for addresses without encryption, except on this computer.
    let is_own = |referer: &str| {
        let uri = referer.parse::<Uri>().ok();
        uri.and_then(|uri| {
            uri.authority().map(|other| other.as_str().eq_ignore_ascii_case(&address.authority()))
        })
        .unwrap_or(false)
    };
    let wants_page = || text("accept").is_some_and(|types| types.contains("text/html"));
    is_reading && (text("referer").is_some_and(is_own) || wants_page())
}

/// The value of our cookie.
pub(crate) fn key<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    cookies(headers).find_map(|cookie| cookie.strip_prefix(name)?.strip_prefix('='))
}

/// What the server gets to see.
pub(crate) fn others(headers: &HeaderMap) -> String {
    cookies(headers).filter(|cookie| !cookie.starts_with(COOKIE)).collect::<Vec<_>>().join("; ")
}

fn cookies(headers: &HeaderMap) -> impl Iterator<Item = &str> {
    let all = headers.get_all(header::COOKIE).iter().filter_map(|value| value.to_str().ok());
    all.flat_map(|value| value.split(';')).map(str::trim).filter(|cookie| !cookie.is_empty())
}

#[cfg(test)]
mod tests {
    use axum::http::Request;

    use super::*;

    fn address() -> Address {
        Address { host: "192.168.1.20".into(), port: 5000 }
    }

    fn parts(method: &str, headers: &[(&str, &str)]) -> Parts {
        let mut request = Request::builder().method(method).uri("/x");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        request.body(()).unwrap().into_parts().0
    }

    #[test]
    fn another_name_that_leads_here_is_refused() {
        assert!(is_for(&address(), &parts("GET", &[("host", "192.168.1.20:5000")])));
        for hosts in [
            &[][..],
            &[("host", "evil.dev:5000")],
            &[("host", "192.168.1.20")],
            &[("host", "192.168.1.20:5001")],
            &[("host", "192.168.1.20:5000"), ("host", "evil.dev")],
        ] {
            assert!(!is_for(&address(), &parts("GET", hosts)), "{hosts:?}");
        }
        let mut whole = parts("GET", &[("host", "192.168.1.20:5000")]);
        whole.uri = "http://evil.dev/".parse().unwrap();
        assert!(!is_for(&address(), &whole));
    }

    #[test]
    fn only_its_own_pages_and_the_user_can_ask() {
        const OWN: &str = "http://192.168.1.20:5000";
        let page = ("accept", "text/html,*/*;q=0.8");
        let fetch =
            |site, mode, dest| [("sec-fetch-site", site), ("sec-fetch-mode", mode), ("sec-fetch-dest", dest)];
        for (method, headers) in [
            ("POST", &[("origin", OWN), ("sec-fetch-site", "same-origin")][..]),
            ("GET", &fetch("same-origin", "no-cors", "script")),
            ("GET", &fetch("none", "navigate", "document")),
            ("GET", &fetch("cross-site", "navigate", "document")),
            ("GET", &[("referer", "http://192.168.1.20:5000/a?b"), ("accept", "*/*")]),
            ("GET", &[page]),
        ] {
            assert!(is_from_itself(&address(), &parts(method, headers)), "{method} {headers:?}");
        }
        for (method, headers) in [
            ("GET", &[("origin", "http://192.168.1.20:5001")][..]),
            ("GET", &[("origin", "null"), page]),
            ("POST", &[("origin", "https://evil.dev"), ("sec-fetch-mode", "navigate")]),
            ("GET", &fetch("same-site", "no-cors", "script")),
            ("GET", &fetch("same-site", "navigate", "iframe")),
            ("POST", &fetch("cross-site", "navigate", "document")),
            ("GET", &fetch("cross-site", "cors", "empty")),
            // Without encryption, a script of another preview only shows by what is missing.
            ("GET", &[("accept", "*/*")]),
            ("GET", &[("accept", "*/*"), ("referer", "http://192.168.1.20:5001/")]),
            ("GET", &[("accept", "*/*"), ("referer", "http://evil.dev/?http://192.168.1.20:5000/")]),
            ("POST", &[page]),
        ] {
            assert!(!is_from_itself(&address(), &parts(method, headers)), "{method} {headers:?}");
        }
    }

    #[test]
    fn the_server_never_sees_a_cookie_of_ours() {
        let sent =
            parts("GET", &[("cookie", "a=1; huxflux_preview_x=key; b=2"), ("cookie", "huxflux_preview_y=k")]);
        assert_eq!(key(&sent.headers, "huxflux_preview_x"), Some("key"));
        assert_eq!(key(&sent.headers, "huxflux_preview"), None);
        assert_eq!(others(&sent.headers), "a=1; b=2");
    }
}
