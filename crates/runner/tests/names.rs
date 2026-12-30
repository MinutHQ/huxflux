//! From the first message to the name of a branch, with a model that is asked in a program of its own.

use std::time::Duration;

use crate::support::{Machine, SOON, git, wait_while, with_repository, workspace_of};
use huxflux_agents::{Activity, Agent, NamedBy, Naming, NewAgent, NewMessage, agent, set_naming};
use huxflux_kernel::{AgentId, RepositoryId};
use huxflux_policy::Caller;
use huxflux_workspaces::WorkspaceState;
use tokio::time::{sleep, timeout};

async fn begin(machine: &Machine, repository: Option<RepositoryId>, text: &str) -> AgentId {
    let message = NewMessage { text: text.into(), ..NewMessage::default() };
    let new = NewAgent { name: None, message: Some(message), repository, ..machine.new_agent() };
    machine.try_create(new).await
}

async fn load(machine: &Machine, id: AgentId) -> Agent {
    machine.hub.read(move |connection| agent(connection, id)).await
}

async fn until_named(machine: &Machine, id: AgentId, name: &str) {
    let waiting = async {
        while load(machine, id).await.name != name {
            sleep(Duration::from_millis(5)).await;
        }
    };
    assert!(timeout(SOON, waiting).await.is_ok(), "{:?}", load(machine, id).await);
}

async fn until_on(machine: &Machine, id: AgentId, line: &str) {
    let waiting = async {
        while workspace_of(machine, id).await.line.as_deref() != Some(line) {
            sleep(Duration::from_millis(5)).await;
        }
    };
    assert!(timeout(SOON, waiting).await.is_ok(), "{:?}", workspace_of(machine, id).await);
}

#[tokio::test]
async fn a_model_names_the_work_and_the_branch_follows() {
    let (machine, folder, repository) = with_repository().await;
    git(&folder, &["branch", "huxflux/fix-login"]).await;
    let id = begin(&machine, Some(repository), "say call it Fix login").await;
    let ready = wait_while(&machine, id, WorkspaceState::Preparing).await;
    until_named(&machine, id, "Fix login").await;
    until_on(&machine, id, "huxflux/fix-login-2").await;
    assert_eq!(workspace_of(&machine, id).await.folder, ready.folder, "the folder never moves");
    machine.until_activity(id, Activity::Idle).await;
    // Nothing about names is part of the conversation.
    machine.until_texts(id, &["say call it Fix login", "call it Fix login"]).await;
}

#[tokio::test]
async fn a_new_branch_never_takes_over_an_old_one() {
    let (machine, folder, repository) = with_repository().await;
    git(&folder, &["branch", "huxflux/worker"]).await;
    let agent = NewAgent { repository: Some(repository), ..machine.new_agent() };
    let id = machine.try_create(agent).await;
    let ready = wait_while(&machine, id, WorkspaceState::Preparing).await;
    assert_eq!((ready.state, ready.line.as_deref()), (WorkspaceState::Ready, Some("huxflux/worker-2")));
}

#[tokio::test]
async fn the_harness_gives_the_name_if_the_user_wants_that() {
    let machine = Machine::start("", |_| {}).await;
    let naming = Naming { by: NamedBy::Harness, ..Naming::default() };
    machine.hub.write(move |tx| set_naming(tx, Caller::User, naming)).await.unwrap();
    let title = "update {\"sessionUpdate\": \"session_info_update\", \"title\": \"Fix login\"}";
    let id = begin(&machine, None, title).await;
    until_named(&machine, id, "Fix login").await;
    assert_eq!(load(&machine, id).await.naming.requests, 0);
}

#[tokio::test]
async fn a_harness_that_is_missing_leaves_the_name_as_it_is() {
    let machine = Machine::start("", |_| {}).await;
    let naming = Naming { harness: Some("missing".into()), ..Naming::default() };
    machine.hub.write(move |tx| set_naming(tx, Caller::User, naming)).await.unwrap();
    let id = begin(&machine, None, "say hi").await;
    let failed = async {
        while load(&machine, id).await.naming.failure.is_none() {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, failed).await.unwrap();
    let agent = load(&machine, id).await;
    assert_eq!(
        (agent.name.as_str(), agent.naming.failure.unwrap().code.as_str()),
        ("say hi", "harness_missing")
    );
    machine.until_texts(id, &["say hi", "hi"]).await;
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn a_question_for_a_name_has_the_limits_of_the_agent() {
    let machine = crate::limits::limited(|_| {}).await;
    let id = begin(&machine, None, "say call it Fix login").await;
    until_named(&machine, id, "Fix login").await;
}
