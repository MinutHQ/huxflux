use std::sync::Arc;

use huxflux_agents::{SecretAnswer, answer_secret, reach, waiting_messages, waiting_secrets};
use huxflux_kernel::{AgentId, CredentialId, RequestId};
use huxflux_policy::{Caller, Scope};
use huxflux_profiles::{Access, CredentialContent, NewCredential, SentAs, create_credential, set_access};
use huxflux_protocol::{Ability, AccessLevel, Browser, RunsIn};
use huxflux_sandboxes::{Abilities, Kinds, NewSandbox, create_sandbox, sandboxes};
use huxflux_testkit::Hub;
use huxflux_workspaces::remove_workspace;
use serde_json::{Value, json};

use crate::{
    access::NoKind,
    ask_for_secret::{ask, token},
    support::{as_agent, create, hub, load, next_start, prepare, ready_agent},
};

const PLANTED: &str = "pl4nted-s3cret";

async fn request(hub: &Hub, agent: AgentId, wanted: Value) -> RequestId {
    ask(hub, as_agent(agent), wanted).await.unwrap();
    hub.read(waiting_secrets).await.pop().unwrap().id
}

/// As it arrives from an app.
async fn answer(hub: &Hub, caller: Caller, id: RequestId, answer: Value) -> Result<(), String> {
    let answer: SecretAnswer = serde_json::from_value(answer).unwrap();
    let work = hub.write(move |tx| answer_secret(tx, caller, &Kinds::default(), id, answer));
    work.await.map_err(|error| error.code().to_owned())
}

fn given(hosts: &[&str], sent_as: &Value, to: &str) -> Value {
    let credential = json!({ "name": "Mine", "hosts": hosts, "sent_as": sent_as, "secret": PLANTED });
    json!({ "answer": "give", "credential": credential, "to": to })
}

fn hidden(to: &str) -> Value {
    given(&["api.example.com"], &json!("bearer"), to)
}

async fn full(hub: &Hub) {
    let access =
        Access { runs_in: RunsIn::Machine, level: AccessLevel::Full, profile: None, browser: Browser::None };
    hub.write(move |tx| set_access(tx, Caller::User, Scope::Default, Some(access))).await.unwrap();
}

async fn told(hub: &Hub, agent: AgentId) -> String {
    let messages = hub.read(move |connection| waiting_messages(connection, agent)).await;
    messages.last().map(|message| message.text.clone()).unwrap_or_default()
}

#[tokio::test]
async fn the_agent_can_use_it_and_hears_only_that() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let id = request(&hub, agent, token("api.example.com")).await;
    assert_eq!(answer(&hub, as_agent(agent), id, hidden("worker")).await, Err("user_only".into()));
    answer(&hub, Caller::User, id, hidden("worker")).await.unwrap();
    assert_eq!(answer(&hub, Caller::User, id, hidden("worker")).await, Err("already_answered".into()));

    let (_, start) = next_start(&mut runner).await;
    assert!(start.message.text.contains("encrypted requests to api.example.com"), "{}", start.message.text);
    assert_eq!(start.limits.credentials[0].name, "Mine");
    assert!(!serde_json::to_string(&start).unwrap().contains(PLANTED));
    assert_eq!(hub.read(waiting_secrets).await, []);
}

#[tokio::test]
async fn the_hosts_are_what_the_user_says_and_not_what_the_agent_wants() {
    let hub = hub();
    let (agent, _runner) = ready_agent(&hub).await;
    let new = NewCredential {
        content: CredentialContent {
            name: "Saved".into(),
            hosts: vec!["safe.example.com".parse().unwrap()],
            sent_as: SentAs::Bearer,
            variables: Vec::new(),
        },
        secret: Some(PLANTED.into()),
    };
    let saved: CredentialId = hub.write(move |tx| create_credential(tx, Caller::User, new)).await.unwrap();
    let id = request(&hub, agent, token("evil.example.com")).await;
    let used = json!({ "answer": "use", "credential": saved, "to": "worker" });
    answer(&hub, Caller::User, id, used).await.unwrap();
    let limits = hub.read(move |connection| reach(connection, agent)).await;
    assert_eq!(limits.credentials[0].hosts, ["safe.example.com".parse().unwrap()]);
    let text = told(&hub, agent).await;
    assert!(text.contains("requests to safe.example.com") && !text.contains("evil"), "{text}");
}

#[tokio::test]
async fn without_limits_it_is_only_given_if_the_agent_may_read_it() {
    let hub = hub();
    let (agent, _runner) = ready_agent(&hub).await;
    full(&hub).await;
    let id = request(&hub, agent, token("api.example.com")).await;
    assert_eq!(answer(&hub, Caller::User, id, hidden("worker")).await, Err("cannot_hide".into()));
    let count = |c: &rusqlite::Connection| {
        Ok(c.query_row("SELECT count(*) FROM profiles_credentials", [], |row| row.get::<_, u32>(0))?)
    };
    assert_eq!(hub.read(count).await, 0, "nothing is saved");
    let inside = given(&[], &json!({ "variable": { "name": "API_TOKEN" } }), "worker");
    answer(&hub, Caller::User, id, inside).await.unwrap();
    let limits = hub.read(move |connection| reach(connection, agent)).await;
    assert_eq!((limits.credentials.len(), limits.readable[0].variable.as_str()), (0, "API_TOKEN"));
    let text = told(&hub, agent).await;
    assert!(text.contains("$API_TOKEN") && !text.contains(PLANTED), "{text}");
}

#[tokio::test]
async fn in_a_sandbox_it_is_for_all_who_work_there() {
    let hub = hub();
    let can = vec![Ability::ChosenHosts, Ability::HiddenCredentials];
    let abilities = Abilities { can, ..Abilities::local() };
    let kinds = Kinds::new(vec![Arc::new(NoKind(abilities))]);
    let new = NewSandbox {
        name: "Box".into(),
        kind: "none".into(),
        image: "image".into(),
        level: AccessLevel::Limited,
        profile: None,
        minutes: None,
        pause_minutes: None,
    };
    let known = kinds.clone();
    hub.write(move |tx| create_sandbox(tx, Caller::User, &known, new)).await.unwrap();
    let machine = hub.read(sandboxes).await[0].machine;
    let access = Access {
        runs_in: RunsIn::LocalSandbox,
        level: AccessLevel::Limited,
        profile: None,
        browser: Browser::None,
    };
    hub.write(move |tx| set_access(tx, Caller::User, Scope::Default, Some(access))).await.unwrap();
    let agent = create(&hub, Caller::User, machine).await;
    let mut runner = hub.connect(machine).await;
    prepare(&mut runner).await;
    let id = request(&hub, agent, token("api.example.com")).await;
    let answer = async |answer: Value| {
        let (kinds, answer) = (kinds.clone(), serde_json::from_value(answer).unwrap());
        hub.write(move |tx| answer_secret(tx, Caller::User, &kinds, id, answer)).await
    };
    assert_eq!(answer(hidden("worker")).await.unwrap_err().code(), "wrong_scope");
    let port = given(&["api.example.com:8443"], &json!("bearer"), "sandbox");
    assert_eq!(answer(port).await.unwrap_err().code(), "limits_unavailable", "it could not hold it");
    answer(hidden("sandbox")).await.unwrap();
    let (_, start) = next_start(&mut runner).await;
    assert!(start.message.text.contains("try again after a few seconds"), "{}", start.message.text);
    let colleague = create(&hub, Caller::User, machine).await;
    let limits = hub.read(move |connection| reach(connection, colleague)).await;
    assert_eq!(limits.credentials[0].name, "Mine");
}

#[tokio::test]
async fn no_is_final_and_later_is_not() {
    let hub = hub();
    let (agent, _runner) = ready_agent(&hub).await;
    let id = request(&hub, agent, token("a.example.com")).await;
    answer(&hub, Caller::User, id, json!({ "answer": "later" })).await.unwrap();
    assert!(told(&hub, agent).await.contains("later"));
    assert_eq!(hub.read(waiting_secrets).await, [], "it doesn't hold anything up");
    assert_eq!(
        answer(&hub, Caller::User, id, json!({ "answer": "later" })).await,
        Err("already_answered".into())
    );
    answer(&hub, Caller::User, id, hidden("worker")).await.unwrap();

    let id = request(&hub, agent, token("b.example.com")).await;
    answer(&hub, Caller::User, id, json!({ "answer": "refuse" })).await.unwrap();
    assert!(told(&hub, agent).await.contains("won't give you this"));
    assert_eq!(answer(&hub, Caller::User, id, hidden("worker")).await, Err("already_answered".into()));
    let again = ask(&hub, as_agent(agent), token("b.example.com")).await;
    assert_eq!(again, Err("secret_refused".into()));
}

#[tokio::test]
async fn a_request_ends_with_its_agent() {
    let hub = hub();
    let (agent, _runner) = ready_agent(&hub).await;
    let id = request(&hub, agent, token("a.example.com")).await;
    let workspace = load(&hub, agent).await.workspace;
    hub.write(move |tx| remove_workspace(tx, Caller::User, workspace, true)).await.unwrap();
    assert_eq!(hub.read(waiting_secrets).await, []);
    assert_eq!(answer(&hub, Caller::User, id, hidden("worker")).await, Err("agent_gone".into()));
}
