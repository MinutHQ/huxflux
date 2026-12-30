#![allow(dead_code, reason = "each test file uses its own part")]

use std::collections::BTreeMap;

use huxflux_agents::{
    Activity, Agent, AgentsListener, Delivery, NewAgent, NewMessage, agent, create_agent, send_message,
};
use huxflux_kernel::{AgentId, CommandId, EntryId, MachineId, Result, TurnId};
use huxflux_policy::{Attempted, Caller, Subject};
use huxflux_protocol::{
    Outcome, PREPARE_WORKSPACE, PrepareWorkspace, START_TURN, StartTurn, TURN_ENDED, TurnEnded, TurnStarted,
    WorkspacePrepared,
};
use huxflux_testkit::{Hub, Runner};

pub(crate) fn hub() -> Hub {
    let migrations = [
        huxflux_policy::MIGRATIONS,
        huxflux_access::MIGRATIONS,
        huxflux_machines::MIGRATIONS,
        huxflux_workspaces::MIGRATIONS,
        huxflux_tools::MIGRATIONS,
        huxflux_agents::MIGRATIONS,
    ];
    huxflux_testkit::hub(&migrations, AgentsListener)
}

pub(crate) fn as_agent(agent: AgentId) -> Caller {
    Caller::Agent(Subject { agent, project: None })
}

pub(crate) fn new_agent(machine: MachineId, name: &str) -> NewAgent {
    NewAgent {
        name: name.into(),
        harness: "claude".into(),
        machine,
        repository: None,
        base: None,
        direct: false,
        settings: BTreeMap::default(),
    }
}

pub(crate) async fn create(hub: &Hub, caller: Caller, machine: MachineId) -> AgentId {
    let created = hub.write(move |tx| create_agent(tx, caller, new_agent(machine, "worker"))).await;
    match created.unwrap() {
        Attempted::Done(id) => id,
        Attempted::NotAllowed(decision) => panic!("{decision:?}"),
    }
}

pub(crate) async fn prepare(runner: &mut Runner) {
    let (command, _) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    runner.done(command, &WorkspacePrepared { folder: "/w/1".into() }).await;
}

/// An agent whose workspace is ready, and its machine.
pub(crate) async fn ready_agent(hub: &Hub) -> (AgentId, Runner) {
    let machine = hub.pair().await;
    let agent = create(hub, Caller::User, machine).await;
    let mut runner = hub.connect(machine).await;
    prepare(&mut runner).await;
    (agent, runner)
}

/// An agent that is working on the message "first".
pub(crate) async fn working_agent(hub: &Hub) -> (AgentId, Runner, TurnId) {
    let (agent, mut runner) = ready_agent(hub).await;
    say(hub, agent, "first").await;
    let turn = start(&mut runner, "first").await;
    (agent, runner, turn)
}

/// The machine starts the next turn, which must be about this message.
pub(crate) async fn start(runner: &mut Runner, text: &str) -> TurnId {
    let (command, start) = next_start(runner).await;
    assert_eq!(start.message.text, text);
    runner.done(command, &TurnStarted { session: Some("session-1".into()) }).await;
    start.turn
}

pub(crate) async fn next_start(runner: &mut Runner) -> (CommandId, StartTurn) {
    runner.expect(START_TURN).await
}

pub(crate) async fn end(runner: &mut Runner, turn: TurnId, outcome: Outcome) {
    runner.say(TURN_ENDED, &TurnEnded { turn, outcome }).await;
}

pub(crate) async fn say(hub: &Hub, to: AgentId, text: &str) -> EntryId {
    send(hub, Caller::User, to, text, Delivery::NextTurn).await.unwrap()
}

pub(crate) async fn send(
    hub: &Hub,
    caller: Caller,
    to: AgentId,
    text: &str,
    delivery: Delivery,
) -> Result<EntryId> {
    let new = NewMessage { text: text.into(), delivery, key: None };
    hub.write(move |tx| send_message(tx, caller, to, new)).await
}

pub(crate) async fn load(hub: &Hub, id: AgentId) -> Agent {
    hub.read(move |connection| agent(connection, id)).await
}

pub(crate) async fn activity(hub: &Hub, id: AgentId) -> Activity {
    load(hub, id).await.activity
}

pub(crate) async fn message_state(hub: &Hub, id: EntryId) -> String {
    hub.read(move |connection| {
        let sql = "SELECT state FROM agents_messages WHERE id = ?1";
        Ok(connection.query_row(sql, [id.to_string()], |row| row.get(0))?)
    })
    .await
}
