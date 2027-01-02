//! What agents of this hub get from elsewhere.

use huxflux_artifacts::{Gift, GivenTo, Receiver, artifact, give_artifact};
use huxflux_exchange::with_homes;
use huxflux_machines::Live;
use huxflux_policy::{Attempted, Caller::User};
use reqwest::Method;
use serde_json::{Value, json};

use crate::support::{
    apps::{Answer, app, fake},
    worker,
};

#[tokio::test]
async fn an_agent_only_gets_what_its_user_gave_it_and_the_home_allows_now() {
    let (app, fake) = (app().await, fake().await);
    let server = app.connect(&fake.url, "token").await;
    let mut info = fake.has("1");
    let id = app.open(&server, &info).await;
    let (path, agent) = (format!("/v1/artifacts/{id}"), worker(&app.hub).await);
    let caller = agent.caller();
    let sees = async || {
        app.get(&path).await;
        app.hub
            .store
            .read(move |connection| artifact(connection, caller, id))
            .await
            .map_err(|error| error.code())
    };
    assert_eq!(
        sees().await.map(drop),
        Err("artifact_not_found"),
        "the home allows it, but the user hasn't given it"
    );
    assert!(!fake.seen().is_empty());

    let to = GivenTo { receiver: Receiver::Agent(agent.agent), gift: Gift::Read };
    app.hub.write(move |tx| give_artifact(tx, User, id, to)).await.unwrap();
    assert_eq!(sees().await.map(drop), Ok(()));

    // The person sees it, and their agents don't.
    fake.answers("agent /api/artifacts/page", Answer { status: 404, ..Answer::default() });
    assert_eq!(sees().await.map(drop), Err("artifact_not_found"));
    fake.says("agent /api/artifacts/page", &info);
    assert_eq!(sees().await.map(drop), Ok(()));
    info["access"]["agents"] = json!([]);
    fake.says("agent /api/artifacts/page", &info);
    assert_eq!(sees().await.map(drop), Err("artifact_not_found"));
}

#[tokio::test]
async fn an_agent_never_gets_a_version_that_only_the_person_may_see() {
    let (app, fake) = (app().await, fake().await);
    let server = app.connect(&fake.url, "token").await;
    let old = fake.has("1");
    let id = app.open(&server, &old).await;
    let agent = worker(&app.hub).await;
    let to = GivenTo { receiver: Receiver::Agent(agent.agent), gift: Gift::Read };
    app.hub.write(move |tx| give_artifact(tx, User, id, to)).await.unwrap();
    fake.has("2");
    fake.says("agent /api/artifacts/page", &old);
    app.get(&format!("/v1/artifacts/{id}")).await;
    let caller = agent.caller();
    let seen = app.hub.store.read(move |connection| artifact(connection, caller, id)).await;
    assert_eq!(seen.map(drop).unwrap_err().code(), "artifact_not_found");
    assert_eq!(app.refused(Method::GET, "/v1/artifacts/other", Value::Null).await, "invalid_id");
}

#[tokio::test]
async fn reading_asks_the_home_first() {
    let (app, fake) = (app().await, fake().await);
    let server = app.connect(&fake.url, "token").await;
    let info = fake.has("1");
    let id = app.open(&server, &info).await;
    let agent = worker(&app.hub).await;
    let to = GivenTo { receiver: Receiver::Agent(agent.agent), gift: Gift::Read };
    app.hub.write(move |tx| give_artifact(tx, User, id, to)).await.unwrap();
    let read = async || {
        let tools = huxflux_artifacts::tools(&Live::default(), &app.hub.files);
        let tool = tools.into_iter().find(|tool| tool.definition().name == "read_artifact").unwrap();
        let tool = with_homes(tool, &app.exchange);
        let content = tool.before_call(&app.hub.store, agent.caller(), json!({ "artifact": 1 })).await?;
        app.hub.store.write(move |tx| tool.call(tx, agent.caller(), content)).await
    };
    assert!(matches!(read().await.unwrap(), Attempted::Done(text) if text.contains("Page")));
    fake.answers("/api/artifacts/page", Answer { status: 429, ..Answer::default() });
    assert!(matches!(read().await, Ok(Attempted::Done(_))));
    fake.answers("/api/artifacts/page", Answer { status: 401, ..Answer::default() });
    assert_eq!(read().await.unwrap_err().code(), "artifact_not_found", "nobody knows what they may see");
    fake.has("1");
    assert!(matches!(read().await, Ok(Attempted::Done(_))));
    fake.answers("agent /api/artifacts/page", Answer { status: 404, ..Answer::default() });
    assert_eq!(read().await.unwrap_err().code(), "artifact_not_found");
}
