use reqwest::Method;
use serde_json::Value;

use crate::support::{
    apps::{Answer, app, fake},
    home, ok,
};

#[tokio::test]
async fn a_copy_goes_when_the_original_was_deleted() {
    let (app, home) = (app().await, home().await);
    let server = app.connect(&home.address(), &home.token).await;
    let there = home.push("1", Value::Null).await;
    let path = format!("/v1/artifacts/{}", app.open(&server, &there).await);
    ok(home.ask(Method::DELETE, &format!("/artifacts/{}", there["id"].as_str().unwrap()))).await;
    assert_eq!(app.refused(Method::GET, &path, Value::Null).await, "artifact_not_found");
}

#[tokio::test]
async fn a_copy_stays_while_its_home_is_away_and_is_hidden_while_the_user_is_signed_out() {
    let (app, fake) = (app().await, fake().await);
    let server = app.connect(&fake.url, "token").await;
    let info = fake.has("1");
    let path = format!("/v1/artifacts/{}", app.open(&server, &info).await);
    let status = |status| fake.answers("/api/artifacts/page", Answer { status, ..Answer::default() });
    for away in [500, 502, 503, 429] {
        status(away);
        app.get(&path).await;
    }
    status(401);
    assert_eq!(app.refused(Method::GET, &path, Value::Null).await, "not_signed_in");
    fake.has("1");
    app.get(&path).await;
    status(403);
    assert_eq!(
        app.refused(Method::GET, &path, Value::Null).await,
        "artifact_not_found",
        "access was taken away"
    );
    fake.has("1");
    assert_eq!(app.refused(Method::GET, &path, Value::Null).await, "artifact_not_found");
    app.open(&server, &info).await;
}
