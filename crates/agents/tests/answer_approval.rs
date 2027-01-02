use crate::support::{as_agent, end, hub, load, new_agent, next_start, ready_agent, start, working_agent};
use huxflux_agents::{answer_approval, create_agent, waiting_messages};
use huxflux_kernel::{AgentId, MachineId, RequestId};
use huxflux_policy::{
    Action, Answer, Attempted, Caller, Decision, Level, Scope, set_level, waiting_requests,
};
use huxflux_protocol::{Author, Outcome, REMOVE_WORKSPACE, SEND_INPUT, SendInput};
use huxflux_testkit::Hub;
use huxflux_tools::{Role, set_role};
use huxflux_workspaces::remove_workspace;
use serde_json::{Value, json};

/// The agent tries to start another worker, which the user has to allow.
async fn attempt(hub: &Hub, agent: AgentId, machine: MachineId, name: &str) -> Attempted<AgentId> {
    let new = new_agent(machine, name);
    let work = hub.write(move |tx| {
        set_level(tx, Caller::User, Scope::Default, Action::StartWorker, Some(Level::Ask))?;
        set_role(tx, agent, Role::Leader, None)?;
        create_agent(tx, as_agent(agent), new)
    });
    work.await.unwrap()
}

async fn ask(hub: &Hub, agent: AgentId, name: &str) -> RequestId {
    let machine = load(hub, agent).await.machine;
    match attempt(hub, agent, machine, name).await {
        Attempted::NotAllowed(Decision::WaitingForUser(id)) => id,
        other => panic!("{other:?}"),
    }
}

async fn answer(hub: &Hub, caller: Caller, id: RequestId, answer: Answer) -> Result<(), &'static str> {
    hub.write(move |tx| answer_approval(tx, caller, id, answer)).await.map_err(|error| error.code())
}

#[tokio::test]
async fn an_agent_that_works_hears_the_answer_in_its_turn_and_can_use_it() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    let id = ask(&hub, agent, "helper").await;
    assert_eq!(answer(&hub, as_agent(agent), id, Answer::Approve).await, Err("user_only"));
    assert_eq!(runner.pending().await, []);

    assert_eq!(answer(&hub, Caller::User, id, Answer::Approve).await, Ok(()));
    let (_, input) = runner.expect::<SendInput>(SEND_INPUT).await;
    assert_eq!(input.turn, turn);
    assert!(input.message.text.starts_with("The user approved this."), "{}", input.message.text);
    assert!(input.message.text.contains("\"helper\""), "{}", input.message.text);
    assert_eq!(answer(&hub, Caller::User, id, Answer::Approve).await, Ok(()));
    assert_eq!(runner.pending().await, [], "told once");

    let machine = load(&hub, agent).await.machine;
    assert!(matches!(attempt(&hub, agent, machine, "helper").await, Attempted::Done(_)));
}

#[tokio::test]
async fn an_agent_that_is_idle_gets_a_turn_with_the_answer() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let id = ask(&hub, agent, "helper").await;
    assert_eq!(answer(&hub, Caller::User, id, Answer::Decline).await, Ok(()));
    let told = hub.read(move |connection| waiting_messages(connection, agent)).await;
    assert_eq!(
        (told[0].author.clone(), told[0].approval),
        (Author::Huxflux {}, Some(id)),
        "not taken for the user's own words"
    );
    let (_, start) = next_start(&mut runner).await;
    assert!(start.message.text.starts_with("The user said no to this:"), "{}", start.message.text);
    let machine = load(&hub, agent).await.machine;
    assert_eq!(attempt(&hub, agent, machine, "helper").await, Attempted::NotAllowed(Decision::Declined));
}

#[tokio::test]
async fn an_answer_counts_even_if_nobody_can_be_told() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let id = ask(&hub, agent, "helper").await;
    let workspace = load(&hub, agent).await.workspace;
    hub.write(move |tx| remove_workspace(tx, Caller::User, workspace, true)).await.unwrap();
    runner.expect::<Value>(REMOVE_WORKSPACE).await;
    assert_eq!(answer(&hub, Caller::User, id, Answer::Approve).await, Ok(()));
    assert_eq!(hub.read(waiting_requests).await, []);
    let left = hub.read(move |connection| waiting_messages(connection, agent)).await;
    assert_eq!(left, [], "no message waits forever");
    assert_eq!(runner.pending().await, []);
}

#[tokio::test]
async fn a_message_from_the_user_does_not_look_like_an_answer() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    end(&mut runner, turn, Outcome::Finished).await;
    crate::support::say(&hub, agent, "hello").await;
    let read =
        move |connection: &rusqlite::Connection| huxflux_agents::transcript(connection, agent, None, 10);
    start(&mut runner, "hello").await;
    let content = hub.read(read).await[0].content.clone();
    assert_eq!(
        content,
        json!({ "text": "hello", "files": [], "reply_to": null, "tags": [], "author": { "kind": "user" }, "approval": null, "about": null, "command": false })
    );
}
