use reqwest::Method;
use serde_json::{Value, json};

use crate::support::{
    apps::{Answer, app, fake},
    next_here, own_page,
};

#[tokio::test]
async fn a_lost_answer_never_makes_two() {
    let (app, fake) = (app().await, fake().await);
    let server = app.connect(&fake.url, "token").await;
    let id = own_page(&app.hub, "mine").await;
    let path = format!("/v1/artifacts/{id}/home");
    let to = json!({ "to": { "server": server, "space": "general" } });
    fake.says("/api/spaces/general/missing", &json!({ "sha256": [] }));
    fake.answers("/api/artifacts", Answer { status: 502, ..Answer::default() });
    assert_eq!(app.refused(Method::POST, &path, to.clone()).await, "unavailable");

    let sent: Value = serde_json::from_str(&fake.seen().last().unwrap().body).unwrap();
    let current = huxflux_commonartifacts::sha256(sent["manifest"].as_str().unwrap().as_bytes());
    let mut info = fake.has("other");
    fake.says("/api/artifacts/page/missing", &json!({ "sha256": [] }));
    fake.says("/api/artifacts/page/versions", &info);
    fake.says("/api/artifacts", &info);
    assert_eq!(
        app.refused(Method::POST, &path, to.clone()).await,
        "broken_answer",
        "it saved something else"
    );
    fake.answers("/api/artifacts", Answer { status: 502, ..Answer::default() });
    assert_eq!(app.refused(Method::POST, &path, to.clone()).await, "unavailable");
    // A newer version doesn't make it another artifact.
    next_here(&app.hub, id, "newer").await;
    info["current"] = current.into();
    fake.says("/api/artifacts", &info);
    assert_eq!(
        app.refused(Method::POST, &path, to).await,
        "broken_answer",
        "the stand-in can't save the next one"
    );

    let seen = fake.seen();
    let keys: Vec<_> = seen.iter().filter(|one| one.path == "/api/artifacts").map(|one| &one.key).collect();
    assert!(keys[0].len() > 20 && keys.iter().all(|key| *key == keys[0]), "{keys:?}");
}
