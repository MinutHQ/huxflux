//! What must not work. Each of these is a real request to a real preview.

use std::time::Duration;

use axum::http::StatusCode;
use huxflux_previews::PreviewReach;
use reqwest::Method;

use crate::{
    showing::socket,
    support::{Browser, Place},
};

async fn status(request: reqwest::RequestBuilder) -> u16 {
    request.send().await.unwrap().status().as_u16()
}

#[tokio::test]
async fn a_link_works_once_and_not_for_long() {
    let place = Place::new();
    let (port, _server) = place.serve("agent").await;
    let opened = place.try_open("agent", port, PreviewReach::ThisComputer).await.unwrap();
    let http = Browser::http(&opened.preview.origin);
    let enter = async |url: &str| status(http.get(url)).await;
    // What a chat does with a link to show it nicely.
    assert_eq!(status(http.head(&opened.link.url)).await, 403);
    assert_eq!(enter(&opened.link.url).await, 200);
    assert_eq!(enter(&opened.link.url).await, 403, "somebody who finds it later");
    for wrong in ["", "?key=", "?key=00"] {
        assert_eq!(enter(&format!("{}/__huxflux/open{wrong}", opened.preview.origin)).await, 403);
    }
    let late = place.previews.link(&place.web, "app", opened.preview.id).unwrap();
    place.web.store.clock.advance(Duration::from_secs(119));
    let later = place.previews.link(&place.web, "app", opened.preview.id).unwrap();
    assert_eq!(enter(&later.url).await, 200);
    place.web.store.clock.advance(Duration::from_secs(1));
    assert_eq!(enter(&late.url).await, 403);
}

#[tokio::test]
async fn nobody_without_the_cookie_sees_anything() {
    let place = Place::new();
    let (port, _server) = place.serve("agent").await;
    let browser = place.show("agent", port).await;
    let ask = |cookie: &str| browser.http.get(&browser.origin).header("cookie", cookie.to_owned());
    let name = browser.cookie.split_once('=').unwrap().0;
    for cookie in [
        "",
        "a=1",
        &format!("{name}="),
        &format!("{name}=00"),
        &browser.cookie.replace(name, "huxflux_preview_1"),
    ] {
        let answer = ask(cookie).send().await.unwrap();
        assert_eq!(answer.status(), StatusCode::FORBIDDEN, "{cookie}");
        assert!(!answer.text().await.unwrap().contains("script"));
    }
    assert_eq!(status(ask(&browser.cookie).header("accept", "text/html")).await, 200);
}

#[tokio::test]
async fn another_name_for_this_computer_is_refused() {
    let place = Place::new();
    let (port, _server) = place.serve("agent").await;
    let browser = place.show("agent", port).await;
    for host in ["evil.dev", &format!("localhost:{port}"), "127.0.0.1"] {
        assert_eq!(status(browser.ask(Method::GET, "/").header("host", host)).await, 421, "{host}");
    }
}

#[tokio::test]
async fn another_website_or_preview_can_not_use_the_browser() {
    let place = Place::new();
    let (port, _server) = place.serve("agent").await;
    let browser = place.show("agent", port).await;
    let (other_port, _other) = place.serve("other").await;
    let other = place.show("other", other_port).await;
    // As if the browser sent the cookie, which it does between previews at the same IP address.
    for (name, value) in [
        ("origin", other.origin.as_str()),
        ("origin", "https://evil.dev"),
        ("origin", "null"),
        ("sec-fetch-site", "same-site"),
        ("sec-fetch-site", "cross-site"),
        ("referer", other.origin.as_str()),
    ] {
        for method in [Method::GET, Method::POST] {
            let sent = browser.bare(method, "/headers").header(name, value);
            assert_eq!(status(sent).await, 403, "{name}: {value}");
        }
    }
    assert!(socket(&browser, "https://evil.dev").await.is_err());
    assert!(socket(&browser, &other.origin).await.is_err());
    // The cookie of one is nothing to the other.
    let swapped = other.http.get(&other.origin).header("cookie", &browser.cookie);
    assert_eq!(status(swapped.header("sec-fetch-site", "same-origin")).await, 403);

    let page = browser.get("/").await;
    let rules = page.headers()["content-security-policy"].to_str().unwrap();
    assert!(rules.contains("frame-ancestors 'self'"), "nobody shows it inside of another page: {rules}");
    assert!(!rules.contains("http:"), "it reaches no other service on this computer: {rules}");
}

#[tokio::test]
async fn a_port_that_another_program_takes_shows_nothing() {
    let place = Place::new();
    let (port, _server) = place.serve("agent").await;
    let browser = place.show("agent", port).await;
    place.ports.0.lock().unwrap().insert(port, "somebody else".into());
    // The connection to the first one ends after a second without use, and until then it is the first one.
    tokio::time::sleep(Duration::from_millis(1200)).await;
    assert_eq!(status(browser.ask(Method::GET, "/")).await, 502);
    let wrong = place.try_open("agent", port, PreviewReach::ThisComputer).await.unwrap_err();
    assert_eq!(wrong.code(), "server_not_found");
}

#[tokio::test]
async fn a_preview_on_this_computer_is_not_in_the_network() {
    let place = Place::new();
    let (port, _server) = place.serve("agent").await;
    let opened = place.try_open("agent", port, PreviewReach::ThisComputer).await.unwrap();
    let at: u16 = opened.preview.origin.rsplit_once(':').unwrap().1.parse().unwrap();
    let probe = tokio::net::UdpSocket::bind("0.0.0.0:0").await.unwrap();
    probe.connect("192.0.2.1:9").await.unwrap();
    let outside = probe.local_addr().unwrap().ip();
    assert!(!outside.is_loopback());
    assert!(tokio::net::TcpStream::connect((outside, at)).await.is_err());
}

#[tokio::test]
async fn in_the_network_it_has_the_address_of_this_computer_and_the_same_rules() {
    let place = Place::new();
    let (port, _server) = place.serve("agent").await;
    let opened = place.open_in_network("agent", port).await;
    let host = reqwest::Url::parse(&opened.preview.origin).unwrap().host_str().unwrap().to_owned();
    assert!(!host.starts_with("127.") && host != "0.0.0.0", "{host}");
    let browser = Browser::enter(&opened).await;
    // Without encryption, a browser doesn't say where a request comes from.
    let ask = |referer: &str| browser.bare(Method::GET, "/headers").header("referer", referer.to_owned());
    assert_eq!(status(ask(&format!("{}/", browser.origin))).await, 200);
    assert_eq!(status(ask(&format!("http://{host}:{port}/"))).await, 403);
    assert_eq!(status(browser.bare(Method::GET, "/")).await, 403);
    assert_eq!(status(browser.bare(Method::GET, "/").header("accept", "text/html")).await, 200);
}
