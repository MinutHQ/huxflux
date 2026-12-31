//! Comments on artifacts whose home is elsewhere.

use reqwest::Method;
use serde_json::{Value, json};

use crate::support::{apps::app, home, ok};

#[tokio::test]
async fn comments_are_written_at_the_home() {
    let (app, home) = (app().await, home().await);
    let server = app.connect(&home.address(), &home.token).await;
    let there = home.push("1", Value::Null).await;
    let path = format!("/v1/artifacts/{}/home/comments", app.open(&server, &there).await);
    let new = json!({ "version": there["current"], "text": "Nice" });
    let made = app.post(&path, new).await;
    let list = home.get(&format!("/artifacts/{}/comments", there["id"].as_str().unwrap())).await;
    assert_eq!((&list["items"][0]["text"], &list["items"][0]["id"]), (&json!("Nice"), &made["id"]));
    let one = format!("{path}/{}", made["id"].as_str().unwrap());
    let changed = ok(app.ask(Method::PATCH, &one).json(&json!({ "text": "Nicer" }))).await;
    assert_eq!(changed["text"], "Nicer");
    ok(app.ask(Method::DELETE, &one)).await;
    assert_eq!(app.get(&path).await["items"], json!([]));
}

#[tokio::test]
async fn only_an_artifact_with_a_home_elsewhere_has_these() {
    let app = app().await;
    let own = crate::support::own_page(&app.hub, "own").await;
    for path in ["home", "home/comments"] {
        let refused = app.refused(Method::GET, &format!("/v1/artifacts/{own}/{path}"), Value::Null).await;
        assert_eq!(refused, "no_home", "{path}");
    }
}
