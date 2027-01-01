use std::collections::{BTreeMap, BTreeSet};

use huxflux_access::{Rights, add_connection};
use huxflux_agents::{
    Activity, Agent, AgentsListener, Delivery, NewAgent, NewMessage, Reading, agent, create_agent, mark_read,
    send_message, transcript,
};
use huxflux_files::{Who, save_file, use_file};
use huxflux_kernel::{AgentId, CommandId, ConnectionId, EntryId, FileHash, MachineId, Result, TurnId};
use huxflux_policy::{Attempted, Caller, Subject};
use huxflux_profiles::Access;
use huxflux_protocol::{
    Outcome, PREPARE_WORKSPACE, PrepareWorkspace, START_TURN, StartTurn, TURN_CURSOR, TURN_ENDED, TURN_ENTRY,
    TURN_SAVED, Tag, TurnCursor, TurnEnded, TurnEntry, TurnSaved, TurnStarted, WorkspacePrepared,
};
use huxflux_store::{Clock, Migration, current_seq};
use huxflux_testkit::{Hub, Runner};
use huxflux_tools::{Role, set_role};

pub(crate) fn hub() -> Hub {
    hub_at(Clock::default())
}

pub(crate) fn hub_at(clock: Clock) -> Hub {
    huxflux_testkit::hub_with_clock(&[&migrations()], |files| AgentsListener::new(files.clone()), clock)
}

pub(crate) fn migrations() -> Vec<Migration> {
    let all = [
        huxflux_policy::MIGRATIONS,
        huxflux_profiles::MIGRATIONS,
        huxflux_access::MIGRATIONS,
        huxflux_machines::MIGRATIONS,
        huxflux_sandboxes::MIGRATIONS,
        huxflux_files::MIGRATIONS,
        huxflux_workspaces::MIGRATIONS,
        huxflux_tools::MIGRATIONS,
        huxflux_agents::MIGRATIONS,
    ];
    all.concat()
}

pub(crate) fn as_agent(agent: AgentId) -> Caller {
    Caller::Agent(Subject { agent, project: None })
}

/// Only leaders can start others.
pub(crate) async fn lead(hub: &Hub, agent: AgentId) -> Caller {
    hub.write(move |tx| set_role(tx, agent, Role::Leader, None)).await.unwrap();
    as_agent(agent)
}

pub(crate) fn new_agent(machine: MachineId, name: &str) -> NewAgent {
    NewAgent {
        account: None,
        name: Some(name.into()),
        message: None,
        harness: "claude".into(),
        machine,
        repository: None,
        base: None,
        project: None,
        direct: false,
        access: None,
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
    let new = NewMessage { text: text.into(), delivery, ..NewMessage::default() };
    hub.write(move |tx| send_message(tx, caller, to, new)).await
}

/// Puts a file into the hub's storage, as if this one had uploaded it.
pub(crate) async fn upload(hub: &Hub, content: &'static [u8], by: Who) -> FileHash {
    let files = hub.files.clone();
    hub.write(move |tx| save_file(tx, &files, content, by, "upload")).await.unwrap().hash
}

/// Whether this one may download it.
pub(crate) async fn can_read(hub: &Hub, who: Who, hash: FileHash) -> bool {
    hub.write(move |tx| use_file(tx, who, hash, &[], "test").map(drop)).await.is_ok()
}

pub(crate) async fn load(hub: &Hub, id: AgentId) -> Agent {
    hub.read(move |connection| agent(connection, id)).await
}

pub(crate) async fn reading(hub: &Hub, id: AgentId) -> Reading {
    load(hub, id).await.reading
}

/// What a device has seen that shows everything so far.
pub(crate) async fn seen(hub: &Hub) -> u64 {
    hub.read(current_seq).await
}

/// The user looks at the chat on some device.
pub(crate) async fn open(hub: &Hub, id: AgentId) {
    let to = seen(hub).await;
    hub.write(move |tx| mark_read(tx, Caller::User, id, to)).await.unwrap();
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

/// A whole turn: the message, a reply, and an end that the harness can go on from later. Returns the message.
pub(crate) async fn talk(hub: &Hub, runner: &mut Runner, agent: AgentId, text: &str) -> (EntryId, StartTurn) {
    let message = say(hub, agent, text).await;
    let (command, start) = next_start(runner).await;
    assert_eq!(start.message.text, text);
    let session = format!("session of {text}");
    let session = start.session.clone().filter(|_| start.fork_at.is_none()).unwrap_or(session);
    runner.say(TURN_SAVED, &TurnSaved { turn: start.turn }).await;
    runner.done(command, &TurnStarted { session: Some(session) }).await;
    let content = serde_json::json!({ "text": format!("reply to {text}") });
    let entry = TurnEntry { turn: start.turn, id: EntryId::generate(), kind: "text".into(), content };
    runner.say(TURN_ENTRY, &entry).await;
    runner.say(TURN_CURSOR, &TurnCursor { turn: start.turn, cursor: format!("after {text}") }).await;
    end(runner, start.turn, Outcome::Finished).await;
    (message, start)
}

/// What the conversation says now, oldest first.
pub(crate) async fn said(hub: &Hub, id: AgentId) -> Vec<String> {
    let entries = hub.read(move |connection| transcript(connection, id, None, 100)).await;
    let text = |entry: &huxflux_agents::Entry| entry.content.get("text")?.as_str().map(str::to_owned);
    entries.iter().rev().filter_map(text).collect()
}

pub(crate) fn bot_rights(machine: MachineId) -> Rights {
    Rights {
        repositories: BTreeSet::new(),
        machines: BTreeSet::from([machine]),
        harnesses: BTreeSet::from(["claude".into()]),
        access: Access::default(),
        workers: 1,
        tokens: 100,
        projects: false,
        answers_permissions: false,
        callbacks: BTreeSet::new(),
    }
}

pub(crate) async fn a_bot(hub: &Hub, name: &'static str, rights: Rights) -> ConnectionId {
    hub.write(move |tx| add_connection(tx, Caller::User, name, None, rights)).await.unwrap().0
}

/// A chat that the bot `Helper` has begun, with one turn that is over.
pub(crate) async fn bot_chat(hub: &Hub) -> (AgentId, Runner, ConnectionId) {
    let machine = hub.pair().await;
    let mut runner = hub.connect(machine).await;
    let bot = a_bot(hub, "Helper", bot_rights(machine)).await;
    let agent = create(hub, Caller::Outside(bot), machine).await;
    prepare(&mut runner).await;
    tell(hub, Caller::Outside(bot), agent, "begin", vec![]).await.unwrap();
    finish_next(&mut runner, "done").await;
    (agent, runner, bot)
}

pub(crate) async fn tell(
    hub: &Hub,
    caller: Caller,
    to: AgentId,
    text: &str,
    tags: Vec<Tag>,
) -> Result<EntryId, &'static str> {
    let new = NewMessage { text: text.into(), tags, ..NewMessage::default() };
    hub.write(move |tx| send_message(tx, caller, to, new)).await.map_err(|error| error.code())
}

/// The agent says this in its next turn, which then ends.
pub(crate) async fn finish_next(runner: &mut Runner, text: &str) -> EntryId {
    let (command, start) = next_start(runner).await;
    runner.done(command, &TurnStarted { session: Some("one".into()) }).await;
    let content = serde_json::json!({ "text": text });
    let entry = TurnEntry { turn: start.turn, id: EntryId::generate(), kind: "text".into(), content };
    let id = entry.id;
    runner.say(TURN_ENTRY, &entry).await;
    end(runner, start.turn, Outcome::Finished).await;
    id
}

/// What the agent says after a message of the user.
pub(crate) async fn reply(hub: &Hub, runner: &mut Runner, agent: AgentId, text: &str) -> EntryId {
    say(hub, agent, "go on").await;
    finish_next(runner, text).await
}
