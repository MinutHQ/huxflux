#![expect(clippy::unwrap_used, clippy::expect_used, reason = "a failed test should stop here")]

mod support;

use std::{path::Path, time::Duration};

use huxflux_kernel::{AgentId, EntryId, Supervisor};
use huxflux_policy::{
    Action, Attempt, Author, Caller, Decision, Evidence, MIGRATIONS, Subject, Terms, authorize, record_grant,
};
use huxflux_store::Store;
use huxflux_testkit::{Client, Events};
use reqwest::Method;
use serde_json::{Value, json};
use support::{Running, hub, local_client, start};
use tokio::sync::oneshot;

/// The next event as its kind and data.
async fn next(events: &mut Events) -> (String, Value) {
    let frame = events.next().await.unwrap();
    (frame.kind, frame.data)
}

async fn level(client: &Client, scope: &str, action: &str) -> Value {
    let (_, settings) = client.get(&format!("/v1/policy?scope={scope}")).await;
    settings.as_array().unwrap().iter().find(|one| one["action"] == action).unwrap().clone()
}

#[tokio::test]
async fn levels_and_presets_apply_from_their_scope() {
    let home = hub().await;
    let client = &home.client;
    let (project, agent) = ("prj_00000000000000000000000000000001", "agt_00000000000000000000000000000001");
    let of = |applies: &str, set: Value| json!({ "action": "merge_main", "level": applies, "set": set });
    assert_eq!(level(client, "default", "merge_main").await, of("if_told", Value::Null));
    assert_eq!(client.get("/v1/policy").await.1, client.get("/v1/policy?scope=default").await.1);

    let mut events = client.follow("").await;
    let change =
        |scope: &str, level: Value| json!({ "scope": scope, "action": "merge_main", "level": level });
    client.post("/v1/policy/levels", &change("default", json!("ask"))).await;
    let changed = json!({ "scope": "default", "action": "merge_main", "level": "ask" });
    let (kind, data) = next(&mut events).await;
    assert_eq!((kind.as_str(), &data["data"], &data["actor"]), ("policy.changed", &changed, &json!("user")));
    for scope in ["default", project, agent] {
        let set = if scope == "default" { json!("ask") } else { Value::Null };
        assert_eq!(level(client, scope, "merge_main").await, of("ask", set), "{scope}");
    }

    client.post("/v1/policy/preset", &json!({ "scope": project, "preset": "autonomous" })).await;
    assert_eq!(level(client, project, "merge_main").await, of("always", json!("always")));
    assert_eq!(level(client, "default", "merge_main").await, of("ask", json!("ask")));
    client.post("/v1/policy/levels", &change(agent, json!("always"))).await;
    assert_eq!(level(client, agent, "merge_main").await, of("ask", json!("always")), "only stricter");
    client.post("/v1/policy/levels", &change("default", Value::Null)).await;
    assert_eq!(level(client, "default", "merge_main").await, of("if_told", Value::Null));

    let preset = json!({ "scope": agent, "preset": "autonomous" });
    let refused = client.refused(Method::POST, "/v1/policy/preset", &preset).await;
    assert_eq!(refused, (400, "preset_scope".into()));
    for (path, content) in [
        ("/v1/policy/levels", change("mch_1", Value::Null)),
        ("/v1/policy/levels", json!({ "scope": "default", "action": "fly", "level": "ask" })),
        ("/v1/policy/preset", json!({ "scope": "default", "preset": "wild" })),
    ] {
        assert_eq!(client.refused(Method::POST, path, &content).await, (400, "invalid_body".into()));
    }
}

/// What an agent caused, saved by the real commands while the hub is off.
async fn while_off(home: &Path, subject: Subject) {
    let (store, service) = Store::open(&home.join("hub.db"), MIGRATIONS).unwrap();
    let (stop, stopped) = oneshot::channel::<()>();
    let running = Supervisor::new(Duration::from_secs(5)).with(service).run(async {
        stopped.await.unwrap();
    });
    let running = tokio::spawn(running);
    let work = store.write(move |tx| {
        for target in ["first", "second"] {
            let attempt = Attempt {
                action: Action::StartProject,
                target: target.into(),
                summary: format!("Start the {target} project"),
                passed_gates: vec![],
            };
            assert!(matches!(authorize(tx, Caller::Agent(subject), attempt)?, Decision::WaitingForUser(_)));
        }
        let message = EntryId::generate();
        let evidence = Evidence { message, author: Author::User, sent_to: subject, sent_at: tx.now() };
        let terms = Terms { gates: vec![], once: false, expires_at_ms: None };
        record_grant(tx, subject, Action::MergeMain, terms, &evidence)
    });
    work.await.unwrap();
    stop.send(()).unwrap();
    running.await.unwrap().unwrap();
}

#[tokio::test]
async fn approvals_are_answered_and_grants_taken_back() {
    let home = hub().await;
    home.hub.end().await;
    let me = Subject { agent: AgentId::generate(), project: None };
    while_off(home.folder.path(), me).await;
    let hub: Running = start(home.folder.path().into()).await;
    let client = local_client(&hub, &home.folder).await;
    let mut events = client.follow("").await;

    let (_, waiting) = client.get("/v1/approvals").await;
    let id = |index: usize| waiting[index]["id"].as_str().unwrap();
    assert_eq!(waiting.as_array().unwrap().len(), 2);
    assert_eq!(waiting[0]["summary"], "Start the first project");
    assert_eq!((&waiting[0]["agent"], &waiting[0]["state"]), (&json!(me.agent), &json!("waiting")));
    for (index, answer) in ["approve", "decline"].into_iter().enumerate() {
        let path = format!("/v1/approvals/{}/answer", id(index));
        client.post(&path, &json!({ "answer": answer })).await;
        let (kind, data) = next(&mut events).await;
        assert_eq!((kind.as_str(), &data["data"]["answer"]), ("approval.answered", &json!(answer)));
        assert_eq!(data["data"]["id"], waiting[index]["id"]);
    }
    assert_eq!(client.get("/v1/approvals").await.1, json!([]));
    let path = format!("/v1/approvals/{}/answer", id(0));
    let changed_mind = client.refused(Method::POST, &path, &json!({ "answer": "decline" })).await;
    assert_eq!(changed_mind, (409, "already_answered".into()));

    let (_, grants) = client.get("/v1/grants").await;
    assert_eq!((&grants[0]["action"], &grants[0]["agent"]), (&json!("merge_main"), &json!(me.agent)));
    assert_eq!(client.get(&format!("/v1/grants?agent={}", me.agent)).await.1, grants);
    let other = AgentId::generate();
    assert_eq!(client.get(&format!("/v1/grants?agent={other}")).await.1, json!([]));
    let path = format!("/v1/grants/{}", grants[0]["id"].as_str().unwrap());
    assert_eq!(client.send(Method::DELETE, &path, &Value::Null).await.0.as_u16(), 204);
    assert_eq!(next(&mut events).await.0, "grant.revoked");
    assert_eq!(client.get("/v1/grants").await.1, json!([]));
}
