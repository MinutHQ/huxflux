//! Every error has the form of the protocol, whatever refuses the request.

use axum::http::header::CONTENT_RANGE;
use reqwest::Method;
use serde_json::Value;

use crate::support::{header, home, refused};

#[tokio::test]
async fn nobody_hears_anything_without_a_valid_token() {
    let home = home().await;
    for (method, path) in [
        (Method::GET, "/me"),
        (Method::DELETE, "/me"),
        (Method::GET, "/nothing"),
        (Method::GET, "/artifacts/%ff"),
        (Method::GET, "/artifacts?space=a&space=b"),
        (Method::POST, "/artifacts"),
    ] {
        let path = format!("/common-artifacts/v1{path}");
        let expected = (401, "not_signed_in".into());
        assert_eq!(refused(home.plain(method.clone(), &path)).await, expected, "{method} {path}");
        assert_eq!(refused(home.plain(method.clone(), &path).bearer_auth("wrong")).await, expected);
    }
}

#[tokio::test]
async fn what_can_not_be_read_is_refused_in_the_same_form() {
    let home = home().await;
    for (method, path, status, code) in [
        (Method::GET, "/artifacts/%ff", 400, "invalid"),
        (Method::GET, "/artifacts?space=general&space=general", 400, "invalid"),
        (Method::GET, "/artifacts?space=unknown", 404, "not_found"),
        (Method::PATCH, "/me", 404, "not_found"),
        (Method::PUT, "/artifacts", 404, "not_found"),
        (Method::DELETE, "/spaces", 404, "not_found"),
    ] {
        assert_eq!(refused(home.ask(method.clone(), path)).await, (status, code.into()), "{method} {path}");
    }
}

#[tokio::test]
async fn a_range_behind_the_end_says_how_long_the_file_is() {
    let home = home().await;
    let made = home.push("hello", Value::Null).await;
    let hash = huxflux_kernel::FileHash::of(b"hello");
    let path = format!("/artifacts/{}/files/{hash}", made["id"].as_str().unwrap());
    let ask = |range: &str| home.ask(Method::GET, &path).header("range", range);
    assert_eq!(ask("bytes=1-2").send().await.unwrap().status().as_u16(), 206);
    assert_eq!(refused(ask("bytes=9-")).await, (416, "invalid_range".into()));
    let refused = ask("bytes=9-").send().await.unwrap();
    assert_eq!(header(&refused, CONTENT_RANGE.as_str()), "bytes */5");
}
