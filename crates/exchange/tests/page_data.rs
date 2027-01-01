//! What a page asks the app around it, for artifacts that are here and elsewhere.

use std::time::{Duration, Instant};

use huxflux_access::KeyReach;
use huxflux_artifacts::{ArtifactSettings, Filter, artifacts, set_artifact_settings, settings};
use huxflux_commonartifacts::{Right, Rights};
use huxflux_kernel::ArtifactId;
use huxflux_policy::Caller::User;
use reqwest::Method;
use serde_json::{Value, json};

use crate::support::{
    Home,
    apps::{Answer, App, app, fake},
    home, key, worker,
};

/// What the page hears.
async fn says(app: &App, id: ArtifactId, asked: Value) -> Value {
    let answer = app.post(&format!("/v1/artifacts/{id}/data"), asked).await;
    assert_eq!(answer.as_object().unwrap().len(), 1, "{answer}");
    answer
}

async fn result(app: &App, id: ArtifactId, asked: Value) -> Value {
    let answer = says(app, id, asked).await;
    answer.get("result").unwrap_or_else(|| panic!("{answer}")).clone()
}

async fn refused(app: &App, id: ArtifactId, asked: Value) -> String {
    let answer = says(app, id, asked).await;
    answer["error"]["code"].as_str().unwrap_or_else(|| panic!("{answer}")).into()
}

async fn set_name(app: &App, name: &'static str) {
    let set = app.hub.write(move |tx| {
        let settings = settings(tx.connection())?;
        set_artifact_settings(tx, User, &ArtifactSettings { name: name.into(), ..settings })
    });
    set.await.unwrap();
}

/// The same as a page at home and one at another server must go the same way.
async fn goes_through_everything(app: &App, id: ArtifactId, name: &str) {
    let start = result(app, id, json!({ "do": "start" })).await;
    assert_eq!(start["me"]["name"], name);
    assert!(start["can"].as_array().unwrap().contains(&json!("use")), "{start}");
    let me = start["me"]["id"].as_str().unwrap().to_owned();
    assert_ne!(me, "");

    let list = result(app, id, json!({ "do": "list", "collection": "tasks" })).await;
    assert_eq!((&list["items"], list.get("next")), (&json!([]), None));
    let add = json!({ "do": "add", "collection": "tasks", "key": "k1", "value": { "text": "a" } });
    let first = result(app, id, add.clone()).await;
    assert_eq!((&first["by"]["person"]["id"], &first["by"]["person"]["name"]), (&json!(me), &json!(name)));
    assert_eq!(result(app, id, add).await, first);
    let record = first["id"].clone();
    let change =
        |rev: u64| json!({ "do": "change", "collection": "tasks", "id": record, "rev": rev, "value": null });
    let done = result(app, id, change(1)).await;
    assert_eq!((&done["value"], &done["rev"]), (&Value::Null, &json!(2)));
    assert_eq!(refused(app, id, change(1)).await, "conflict");
    let changes = |after: &Value| json!({ "do": "changes", "collection": "tasks", "after": after });
    let news = result(app, id, changes(&list["after"])).await;
    assert_eq!(news["changed"], json!([done]));
    let remove = json!({ "do": "remove", "collection": "tasks", "id": record });
    assert_eq!(result(app, id, remove).await, json!({}));
    let news = result(app, id, changes(&news["after"])).await;
    assert_eq!(news["removed"], json!([record]));
    assert_eq!(refused(app, id, changes(&json!("999"))).await, "gone");

    assert_eq!(refused(app, id, json!({ "do": "list", "collection": "other" })).await, "not_found");
    let large = json!({ "do": "add", "collection": "tasks", "key": "k2", "value": "x".repeat(65 * 1024) });
    assert_eq!(refused(app, id, large).await, "too_large");
}

async fn elsewhere(app: &App, home: &Home, data: Value, rights: Rights) -> ArtifactId {
    let there = home.push("page", data).await;
    let token = key(&home.hub, "Hub", KeyReach::Everything, rights).await.1;
    let server = app.connect(&home.address(), &token).await;
    app.open(&server, &there).await
}

#[tokio::test]
async fn a_page_saves_the_same_way_here_and_elsewhere() {
    let (app, home) = (app().await, home().await);
    set_name(&app, "Ada").await;
    let data = json!({ "tasks": { "change": "all" } });
    let here = worker(&app.hub).await.saving_page(&app.hub, "here", data.clone()).await;
    goes_through_everything(&app, here, "Ada").await;
    let there = elsewhere(&app, &home, data, Rights::all()).await;
    goes_through_everything(&app, there, "The user").await;
}

#[tokio::test]
async fn whoever_waits_hears_of_what_others_save_elsewhere() {
    let (app, home) = (app().await, home().await);
    let id = elsewhere(&app, &home, json!({ "tasks": {} }), Rights::all()).await;
    let after = result(&app, id, json!({ "do": "list", "collection": "tasks" })).await["after"].clone();
    let asked = json!({ "do": "changes", "collection": "tasks", "after": after, "wait": 65535 });
    let start = Instant::now();
    let adds = async {
        tokio::task::yield_now().await;
        let others = home
            .hub
            .store
            .read(|connection| artifacts(connection, User, Filter { limit: 1, ..Filter::default() }));
        let path = format!("/artifacts/{}/data/tasks", others.await.unwrap()[0].id);
        let add = home.agent(Method::POST, &path).header("idempotency-key", "a");
        crate::support::created(add.json(&json!({ "value": 1 }))).await
    };
    let (news, _) = tokio::join!(result(&app, id, asked), adds);
    assert_eq!(news["changed"][0]["by"]["agent"]["name"], "Report");
    assert!(start.elapsed() < Duration::from_secs(15));
}

#[tokio::test]
async fn a_page_gets_no_more_elsewhere_than_the_user_has_there() {
    let (app, home) = (app().await, home().await);
    let reads: Rights = [Right::Read].into_iter().collect();
    let id = elsewhere(&app, &home, json!({ "tasks": {} }), reads).await;
    assert_eq!(result(&app, id, json!({ "do": "start" })).await["can"], json!(["read"]));
    result(&app, id, json!({ "do": "list", "collection": "tasks" })).await;
    let add = json!({ "do": "add", "collection": "tasks", "key": "a", "value": 1 });
    assert_eq!(refused(&app, id, add).await, "not_allowed");
}

#[tokio::test]
async fn a_hostile_page_reaches_nothing_else() {
    let app = app().await;
    let worker = worker(&app.hub).await;
    let data = json!({ "tasks": {} });
    let id = worker.saving_page(&app.hub, "here", data.clone()).await;
    let other = worker.saving_page(&app.hub, "other", json!({ "secrets": {} })).await;
    let add = |more: Value| {
        let mut asked = json!({ "do": "add", "collection": "tasks", "key": "k", "value": 1 });
        asked.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        asked
    };
    for more in [
        json!({ "artifact": other }),
        json!({ "id": other }),
        json!({ "agreed": true }),
        json!({ "by": { "person": { "id": "x", "name": "Kim" } } }),
    ] {
        assert_eq!(refused(&app, id, add(more.clone())).await, "invalid", "{more}");
    }
    for name in ["secrets", "../../x/data/secrets", "__proto__", "", "tasks/changes", "tasks?x=1"] {
        for asked in [json!({ "do": "list", "collection": name }), add(json!({ "collection": name }))] {
            assert_eq!(refused(&app, id, asked).await, "not_found", "{name}");
        }
    }
    let wrong = [json!({ "do": "ask" }), json!({ "do": "publish" }), json!([]), json!(1), json!({})];
    for asked in wrong {
        assert_eq!(refused(&app, id, asked).await, "invalid");
    }
    let deep = format!(r#"{{"do":"add","collection":"tasks","key":"k","value":{}}}"#, "[".repeat(100_000));
    let path = format!("/v1/artifacts/{id}/data");
    let answer: Value = app.ask(Method::POST, &path).body(deep).send().await.unwrap().json().await.unwrap();
    assert_eq!(answer["error"]["code"], "invalid");
    let list = result(&app, other, json!({ "do": "list", "collection": "secrets" })).await;
    assert_eq!(list["items"], json!([]));
}

#[tokio::test]
async fn no_page_keeps_another_server_waiting_for_long() {
    let (app, fake) = (app().await, fake().await);
    let server = app.connect(&fake.url, "token").await;
    let id = app.open(&server, &fake.has("1")).await;
    says(&app, id, json!({ "do": "changes", "collection": "tasks", "after": "1", "wait": 65535 })).await;
    assert_eq!(fake.seen().last().unwrap().query, "after=1&wait=20");
}

#[tokio::test]
async fn a_page_elsewhere_can_not_leave_its_collection() {
    let (app, fake) = (app().await, fake().await);
    let server = app.connect(&fake.url, "token").await;
    let id = app.open(&server, &fake.has("1")).await;
    let before = fake.seen().len();
    for name in ["../../other/data/secrets", "a/b", "..", ".", "a?b", "a#b", "%2e%2e"] {
        let answer = says(&app, id, json!({ "do": "list", "collection": name })).await;
        assert!(answer.get("error").is_some(), "{name}");
        let remove = says(&app, id, json!({ "do": "remove", "collection": "tasks", "id": name })).await;
        assert!(remove.get("error").is_some(), "{name}");
    }
    for seen in &fake.seen()[before..] {
        assert!(
            seen.path.starts_with("/api/artifacts/page/data/") || seen.path == "/api/artifacts/page",
            "{}",
            seen.path
        );
    }
}

#[tokio::test]
async fn a_page_that_floods_is_stopped() {
    let app = app().await;
    let id = worker(&app.hub).await.saving_page(&app.hub, "here", json!({ "tasks": {} })).await;
    let mut codes = Vec::new();
    for number in 0..260 {
        let add = json!({ "do": "add", "collection": "tasks", "key": number.to_string(), "value": 1 });
        codes.push(says(&app, id, add).await["error"]["code"].clone());
    }
    assert!(codes[..200].iter().all(Value::is_null));
    assert!(codes.contains(&json!("rate_limited")));
    result(&app, id, json!({ "do": "list", "collection": "tasks" })).await;
}

#[tokio::test]
async fn a_home_that_is_away_or_says_nonsense_is_unavailable() {
    let (app, fake) = (app().await, fake().await);
    let server = app.connect(&fake.url, "token").await;
    let id = app.open(&server, &fake.has("1")).await;
    // It doesn't say who the user is, and the page would show someone else's as theirs.
    assert_eq!(refused(&app, id, json!({ "do": "start" })).await, "unavailable");
    let list = json!({ "do": "list", "collection": "tasks" });
    for (status, body, code) in [
        (200, "<html>", "unavailable"),
        (503, "", "unavailable"),
        (429, "", "rate_limited"),
        (403, "", "not_allowed"),
        (401, "", "not_signed_in"),
    ] {
        let answer = Answer { status, body: body.into(), ..Answer::default() };
        fake.answers("/api/artifacts/page/data/tasks", answer);
        assert_eq!(refused(&app, id, list.clone()).await, code, "{status}");
    }
}

#[tokio::test]
async fn nobody_but_the_user_asks_for_a_page() {
    let app = app().await;
    let id = ArtifactId::generate();
    assert_eq!(refused(&app, id, json!({ "do": "start" })).await, "not_found");
    let maker = worker(&app.hub).await;
    let old = maker.saving_page(&app.hub, "here", json!({ "tasks": {} })).await;
    app.ask(Method::DELETE, &format!("/v1/artifacts/{old}")).send().await.unwrap();
    assert_eq!(refused(&app, old, json!({ "do": "list", "collection": "tasks" })).await, "gone");
}
