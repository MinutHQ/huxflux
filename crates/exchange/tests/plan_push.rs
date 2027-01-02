use huxflux_artifacts::{Gift, GivenTo, Receiver, give_artifact};
use huxflux_commonartifacts::Rights;
use huxflux_exchange::{ExchangeService, tools};
use huxflux_kernel::{Result, Service};
use huxflux_policy::{Answer, Attempted, Caller::User, Decision, answer_request};
use reqwest::Method;
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

use crate::support::{
    Worker,
    apps::{App, app, fake},
    home, next_there, ok, own_page, worker,
};

/// As if the agent used the tool in its turn.
async fn push(app: &App, by: Worker, content: Value) -> Result<Attempted<String>> {
    let tool = tools(&app.exchange).remove(0);
    let content = tool.before_call(&app.hub.store, by.caller(), content).await?;
    app.hub.store.write(move |tx| tool.call(tx, by.caller(), content)).await
}

#[tokio::test]
async fn an_agent_pushes_after_the_user_saw_what_goes_where() {
    let (app, home) = (app().await, home().await);
    app.connect(&home.address(), &home.token).await;
    let agent = worker(&app.hub).await;
    let id = agent.page(&app.hub, "mine").await;
    let places = push(&app, agent, json!({ "artifact": 1 })).await.unwrap();
    assert!(matches!(places, Attempted::Done(text) if text.contains("Huxflux / No project")));
    let wanted = json!({ "artifact": 1, "to": "Huxflux / No project" });
    let Attempted::NotAllowed(Decision::WaitingForUser(request)) =
        push(&app, agent, wanted.clone()).await.unwrap()
    else {
        panic!("the user has to be asked");
    };
    let summary = app.hub.read(move |connection| {
        let sql = "SELECT summary FROM policy_requests WHERE id = ?1";
        Ok(connection.query_row(sql, [request.to_string()], |row| row.get::<_, String>(0))?)
    });
    let summary = summary.await;
    for shown in [home.address().as_str(), "No project", "index.html"] {
        assert!(summary.contains(shown), "{summary}");
    }
    assert_eq!(home.get("/artifacts").await["items"], json!([]));

    app.hub.write(move |tx| answer_request(tx, User, request, Answer::Approve)).await.unwrap();
    let mut events = app.hub.store.subscribe();
    assert!(matches!(push(&app, agent, wanted).await.unwrap(), Attempted::Done(_)));
    let stop = CancellationToken::new();
    let service = tokio::spawn(Box::new(ExchangeService(app.exchange.clone())).run(stop.clone()));
    while events.recv().await.unwrap().kind != "artifact.pushed" {}
    let there = home.get("/artifacts").await;
    let by = &there["items"][0]["updatedBy"];
    assert_eq!((&there["items"][0]["title"], &by["agent"]["name"]), (&json!("Sales"), &json!("worker")));
    assert_eq!(app.get(&format!("/v1/artifacts/{id}/home")).await["has_diverged"], false);
    stop.cancel();
    service.await.unwrap().unwrap();
}

#[tokio::test]
async fn an_agent_cannot_pass_on_what_came_from_elsewhere() {
    let (app, home) = (app().await, home().await);
    let server = app.connect(&home.address(), &home.token).await;
    let there = home.push("theirs", Value::Null).await;
    let id = app.open(&server, &there).await;
    let agent = worker(&app.hub).await;
    let hidden = push(&app, agent, json!({ "artifact": 1 })).await.unwrap_err();
    assert_eq!(hidden.code(), "artifact_not_found");
    let to = GivenTo { receiver: Receiver::Agent(agent.agent), gift: Gift::Write };
    app.hub.write(move |tx| give_artifact(tx, User, id, to)).await.unwrap();
    let all = Rights::all();
    app.hub.write(move |tx| huxflux_artifacts::set_home_rights(tx, id, &all)).await.unwrap();
    assert_eq!(push(&app, agent, json!({ "artifact": 1 })).await.unwrap_err().code(), "not_yours");
}

#[tokio::test]
async fn whoever_was_faster_wins_and_the_user_chooses() {
    let (app, home) = (app().await, home().await);
    let server = app.connect(&home.address(), &home.token).await;
    let id = own_page(&app.hub, "1").await;
    let path = format!("/v1/artifacts/{id}/home");
    let to = json!({ "to": { "server": server, "space": "general" } });
    app.post(&path, to.clone()).await;
    assert_eq!(app.refused(Method::POST, &path, to).await, "has_home");
    let there = home.get("/artifacts").await["items"][0].clone();
    ok(next_there(&home, &there, "theirs").await).await;
    // The hub hasn't looked since, so both have changed it.
    crate::support::next_here(&app.hub, id, "ours").await;
    assert_eq!(app.refused(Method::POST, &path, json!({})).await, "conflict");
    assert_eq!(app.get(&path).await["has_diverged"], true);
    let shown = app.get(&format!("/v1/artifacts/{id}")).await;
    assert_eq!(shown["data"]["version"], 2, "nothing replaces it by itself");
    ok(app.ask(Method::POST, &format!("{path}/newest"))).await;
    assert_eq!(app.get(&path).await["has_diverged"], false);
    let shown = app.get(&format!("/v1/artifacts/{id}")).await;
    assert_eq!(shown["data"]["version"], 3);
}

#[tokio::test]
async fn only_files_of_the_version_are_sent() {
    let (app, fake) = (app().await, fake().await);
    let server = app.connect(&fake.url, "token").await;
    let id = own_page(&app.hub, "mine").await;
    fake.says("/api/spaces/general/missing", &json!({ "sha256": ["a".repeat(64)] }));
    let to = json!({ "to": { "server": server, "space": "general" } });
    let refused = app.refused(Method::POST, &format!("/v1/artifacts/{id}/home"), to).await;
    assert_eq!(refused, "broken_answer");
    assert!(!fake.seen().iter().any(|seen| seen.path.contains("/files/")));
}
