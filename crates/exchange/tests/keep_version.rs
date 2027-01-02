use huxflux_kernel::FileHash;
use reqwest::Method;
use serde_json::{Value, json};

use crate::support::{
    apps::{Answer, app, fake},
    home, next_there, ok,
};

#[tokio::test]
async fn an_artifact_from_elsewhere_is_shown_as_it_is_there_now() {
    let (app, home) = (app().await, home().await);
    let server = app.connect(&home.address(), &home.token).await;
    let there = home.push("1", Value::Null).await;
    let list = app.get(&format!("/v1/artifact-servers/{server}/artifacts")).await;
    assert_eq!(list["items"][0]["id"], there["id"]);
    let id = app.open(&server, &there).await;
    assert_eq!(app.open(&server, &there).await, id, "the same one again");
    let path = format!("/v1/artifacts/{id}");
    assert_eq!(app.get(&path).await["data"]["origin"], "elsewhere");

    ok(next_there(&home, &there, "2").await).await;
    let shown = app.get(&path).await;
    assert_eq!(shown["data"]["version"], 2);
    assert_eq!(
        shown["data"]["versions"].as_array().unwrap().iter().filter(|one| one["copied"] == true).count(),
        2
    );
    let info = app.get(&format!("{path}/home")).await;
    assert_eq!((&info["has_diverged"], &info["server"]), (&json!(false), &json!(server)));
    assert_eq!(info["can"], json!(["read", "use", "comment", "write"]));
}

#[tokio::test]
async fn nothing_is_kept_that_is_not_what_it_says() {
    let (app, fake) = (app().await, fake().await);
    let server = app.connect(&fake.url, "token").await;
    let info = fake.has("true");
    let file = format!("/api/artifacts/page/files/{}", FileHash::of(b"true"));
    let version = format!("/api/artifacts/page/versions/{}", info["current"].as_str().unwrap());
    let list = format!("/v1/artifact-servers/{server}/artifacts");
    let refused = async || app.refused(Method::POST, &list, json!({ "id": "page" })).await;
    let says = |body: &str| Answer { status: 200, body: body.into(), ..Answer::default() };

    fake.answers(&file, says("fals"));
    assert_eq!(refused().await, "broken_answer", "the same size with another content");
    fake.answers(&file, says("true and much more"));
    assert_eq!(refused().await, "broken_answer");
    fake.answers(&version, says("{}"));
    assert_eq!(refused().await, "broken_answer", "a manifest with another hash");
    assert_eq!(app.get("/v1/artifacts").await["data"].as_array().unwrap().len(), 0);
    assert_eq!(app.refused(Method::POST, &list, json!({ "id": "../me" })).await, "not_found");
    assert!(fake.seen().iter().all(|seen| seen.path.starts_with("/api/") || seen.token.is_empty()));
}

#[tokio::test]
async fn a_file_can_come_from_another_place_that_never_gets_the_token() {
    let (app, one, storage) = (app().await, fake().await, fake().await);
    let server = app.connect(&one.url, "secret").await;
    let info = one.has("hello");
    let file = format!("/api/artifacts/page/files/{}", FileHash::of(b"hello"));
    let to = |url: &str| Answer { status: 307, location: format!("{url}/file"), ..Answer::default() };
    one.answers(&file, to(&storage.url));
    storage.answers("/file", to(&one.url));
    let list = format!("/v1/artifact-servers/{server}/artifacts");
    let refused = app.refused(Method::POST, &list, json!({ "id": "page" })).await;
    assert_eq!(refused, "broken_answer", "only once");
    storage.answers("/file", Answer { status: 200, body: "hello".into(), ..Answer::default() });
    app.open(&server, &info).await;
    assert!(storage.seen().iter().all(|seen| seen.path == "/file" && seen.token.is_empty()));
    assert!(!one.seen().iter().any(|seen| seen.path == "/file"));
}
