//! Commands of the harness: what is offered, and which messages run one.

use std::collections::BTreeMap;

use crate::support::{
    as_agent, create, end, hub, lead, load, message_state, new_agent, next_start, prepare, ready_agent, said,
    send, start, talk, working_agent,
};
use huxflux_agents::{
    AsCommand, Commands, CommandsFrom, Delivery, NamedBy, Naming, NewAgent, NewMessage, change_harness,
    commands, create_agent, last_turns, send_message, set_naming, tell_agent, transcript,
};
use huxflux_kernel::{AgentId, EntryId, MachineId, Result};
use huxflux_policy::{Attempted, Caller};
use huxflux_protocol::{
    AGENT_COMMANDS, AgentCommands, CommandSource, OfferedCommand, Outcome, SESSION_LOST, StartTurn,
    TurnStarted,
};
use huxflux_testkit::{Hub, Runner};
use huxflux_workspaces::add_repository;

fn offered(name: &str, source: Option<CommandSource>) -> OfferedCommand {
    OfferedCommand {
        name: name.into(),
        description: format!("Does {name}"),
        hint: None,
        source,
        is_skill: false,
    }
}

async fn list(runner: &mut Runner, agent: AgentId, harness: &str, names: &[&str]) {
    let commands = names.iter().map(|name| offered(name, None)).collect();
    runner.say(AGENT_COMMANDS, &AgentCommands { agent, harness: harness.into(), commands }).await;
}

async fn known(hub: &Hub, agent: AgentId) -> Commands {
    hub.read(move |connection| commands(connection, agent)).await
}

async fn names(hub: &Hub, agent: AgentId) -> Vec<String> {
    known(hub, agent).await.commands.into_iter().map(|command| command.name).collect()
}

async fn write(hub: &Hub, caller: Caller, to: AgentId, text: &str, command: AsCommand) -> Result<EntryId> {
    let new = NewMessage { text: text.into(), command, ..NewMessage::default() };
    hub.write(move |tx| send_message(tx, caller, to, new)).await
}

async fn run(hub: &Hub, to: AgentId, text: &str) -> EntryId {
    write(hub, Caller::User, to, text, AsCommand::Always).await.unwrap()
}

/// How the newest turn failed.
async fn failure(hub: &Hub) -> Option<String> {
    let last = hub.read(last_turns).await.pop().unwrap();
    last.failure.map(|failure| failure.code)
}

fn sent(start: &StartTurn) -> (&str, bool) {
    (&start.message.text, start.message.command)
}

async fn events(hub: &Hub, kind: &'static str) -> usize {
    let sql = "SELECT count(*) FROM events WHERE kind = ?1";
    hub.read(move |connection| Ok(connection.query_row(sql, [kind], |row| row.get(0))?)).await
}

#[tokio::test]
async fn the_newest_list_is_kept_for_each_harness() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let nothing = known(&hub, agent).await;
    assert_eq!((nothing.from, nothing.seen_at_ms, nothing.commands.len()), (None, None, 0));
    list(&mut runner, agent, "claude", &["review", "compact"]).await;
    let now = known(&hub, agent).await;
    assert_eq!((now.from, now.seen_at_ms.is_some()), (Some(CommandsFrom::Agent), true));
    assert_eq!(names(&hub, agent).await, ["review", "compact"]);
    list(&mut runner, agent, "claude", &["review", "compact"]).await;
    assert_eq!(events(&hub, "agent.commands_changed").await, 1, "nothing changed");
    list(&mut runner, agent, "claude", &["compact"]).await;
    assert_eq!(events(&hub, "agent.commands_changed").await, 2);
    assert_eq!(names(&hub, agent).await, ["compact"]);

    hub.write(move |tx| change_harness(tx, Caller::User, agent, ("codex", None), BTreeMap::new()))
        .await
        .unwrap();
    assert_eq!(names(&hub, agent).await, [""; 0], "those of the other harness don't apply");
    list(&mut runner, agent, "codex", &["status"]).await;
    // It comes late from the program that has just ended.
    list(&mut runner, agent, "claude", &["review"]).await;
    let now = known(&hub, agent).await;
    assert_eq!((now.harness.as_str(), now.commands[0].name.as_str()), ("codex", "status"));
    hub.write(move |tx| change_harness(tx, Caller::User, agent, ("claude", None), BTreeMap::new()))
        .await
        .unwrap();
    assert_eq!(names(&hub, agent).await, ["review"]);
}

#[tokio::test]
async fn a_machine_can_list_only_for_its_own_agents() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    list(&mut runner, agent, "claude", &["review"]).await;
    let mut other = hub.connect(hub.pair().await).await;
    list(&mut other, agent, "claude", &["steal"]).await;
    assert_eq!(names(&hub, agent).await, ["review"]);
}

#[tokio::test]
async fn hundreds_of_commands_are_stored_once() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let many: Vec<_> = (0..400).map(|number| format!("command-{number}")).collect();
    let many: Vec<_> = many.iter().map(String::as_str).collect();
    let second = create(&hub, Caller::User, load(&hub, agent).await.machine).await;
    prepare(&mut runner).await;
    list(&mut runner, agent, "claude", &["old"]).await;
    list(&mut runner, agent, "claude", &many).await;
    list(&mut runner, second, "claude", &many).await;
    assert_eq!(names(&hub, agent).await, many);
    assert_eq!(names(&hub, second).await, many);
    let sql = "SELECT count(*) FROM agents_command_lists";
    let lists: u32 = hub.read(move |connection| Ok(connection.query_row(sql, [], |row| row.get(0))?)).await;
    assert_eq!(lists, 1, "what nobody has any more is gone");
}

#[tokio::test]
async fn a_new_agent_shows_what_the_last_one_like_it_had() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let commands = vec![offered("review", None), offered("deploy", Some(CommandSource::Repository))];
    runner.say(AGENT_COMMANDS, &AgentCommands { agent, harness: "claude".into(), commands }).await;
    let machine = load(&hub, agent).await.machine;
    let same = known(&hub, create(&hub, Caller::User, machine).await).await;
    assert_eq!((same.from, same.commands.len()), (Some(CommandsFrom::SameRepository), 2));
    assert!(same.seen_at_ms.is_some());

    let elsewhere = with_repository(&hub, machine).await;
    let other = known(&hub, elsewhere).await;
    assert_eq!(other.from, Some(CommandsFrom::SameMachine));
    assert_eq!(names(&hub, elsewhere).await, ["review"], "the other repository's own are left out");
    let far = create(&hub, Caller::User, hub.pair().await).await;
    assert_eq!(known(&hub, far).await.from, None);
}

async fn with_repository(hub: &Hub, machine: MachineId) -> AgentId {
    let url = Some("https://example.com/app.git");
    let repository = hub.write(move |tx| add_repository(tx, Caller::User, "app", url)).await.unwrap();
    let new = NewAgent { repository: Some(repository), ..new_agent(machine, "other") };
    match hub.write(move |tx| create_agent(tx, Caller::User, new)).await.unwrap() {
        Attempted::Done(id) => id,
        Attempted::NotAllowed(decision) => panic!("{decision:?}"),
    }
}

#[tokio::test]
async fn what_the_user_writes_runs_a_command_only_if_there_is_one() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    list(&mut runner, agent, "claude", &["review"]).await;
    for (text, command, runs) in [
        ("/review the diff", AsCommand::IfKnown, true),
        ("/review", AsCommand::Never, false),
        ("/home/me/app is broken", AsCommand::IfKnown, false),
        ("/gone", AsCommand::IfKnown, false),
        ("/brand-new", AsCommand::Always, true),
    ] {
        write(&hub, Caller::User, agent, text, command).await.unwrap();
        let (command, start) = next_start(&mut runner).await;
        assert_eq!(sent(&start), (text, runs), "exactly as it was written");
        runner.done(command, &TurnStarted { session: Some("s".into()) }).await;
        end(&mut runner, start.turn, Outcome::Finished).await;
    }
    let shown = hub.read(move |connection| transcript(connection, agent, None, 100)).await;
    let first = &shown.last().unwrap().content;
    assert_eq!((&first["text"], &first["command"]), (&"/review the diff".into(), &true.into()));
    let wrong = write(&hub, Caller::User, agent, "/logout", AsCommand::Always).await.unwrap_err();
    assert_eq!(wrong.code(), "command_left_out");
}

#[tokio::test]
async fn nobody_else_can_run_a_command() {
    let hub = hub();
    let off = Naming { by: NamedBy::Off, ..Naming::default() };
    hub.write(move |tx| set_naming(tx, Caller::User, off)).await.unwrap();
    let (agent, mut runner, first) = working_agent(&hub).await;
    list(&mut runner, agent, "claude", &["compact"]).await;
    let machine = load(&hub, agent).await.machine;
    let other = create(&hub, Caller::User, machine).await;
    let leader = lead(&hub, other).await;
    let helper = hub.write(move |tx| create_agent(tx, leader, new_agent(machine, "helper"))).await.unwrap();
    let Attempted::Done(helper) = helper else { panic!("not allowed") };
    prepare(&mut runner).await;
    prepare(&mut runner).await;
    for how in [AsCommand::IfKnown, AsCommand::Always] {
        write(&hub, as_agent(other), helper, "/compact", how).await.unwrap();
        let (command, start) = next_start(&mut runner).await;
        assert_eq!(sent(&start), ("/compact", false), "from another worker");
        runner.done(command, &TurnStarted { session: Some("s".into()) }).await;
        end(&mut runner, start.turn, Outcome::Finished).await;
    }
    hub.write(move |tx| tell_agent(tx, agent, "x".into(), "/compact".into())).await.unwrap();
    end(&mut runner, first, Outcome::Finished).await;
    assert_eq!(sent(&next_start(&mut runner).await.1), ("/compact", false), "news from the hub");
}

#[tokio::test]
async fn a_command_waits_for_a_turn_of_its_own() {
    let hub = hub();
    let (agent, mut runner, first) = working_agent(&hub).await;
    list(&mut runner, agent, "claude", &["review"]).await;
    let command = NewMessage {
        text: "/review".into(),
        delivery: Delivery::ThisTurn,
        command: AsCommand::Always,
        ..NewMessage::default()
    };
    hub.write(move |tx| send_message(tx, Caller::User, agent, command)).await.unwrap();
    send(&hub, Caller::User, agent, "then this", Delivery::NextTurn).await.unwrap();
    assert_eq!(runner.pending().await, [], "agents don't look for commands in a running turn");
    end(&mut runner, first, Outcome::Finished).await;
    let (command, start) = next_start(&mut runner).await;
    assert_eq!(sent(&start), ("/review", true));
    // By now, the skill was deleted.
    runner.fail(command, "command_not_found").await;
    assert_eq!(sent(&next_start(&mut runner).await.1), ("then this", false), "the rest of the queue goes on");
}

#[tokio::test]
async fn a_command_never_takes_the_place_of_the_history() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    talk(&hub, &mut runner, agent, "one").await;
    hub.write(move |tx| change_harness(tx, Caller::User, agent, ("codex", None), BTreeMap::new()))
        .await
        .unwrap();
    let early = write(&hub, Caller::User, agent, "/review", AsCommand::Always).await.unwrap_err();
    assert_eq!(early.code(), "command_too_early");
    assert_eq!(runner.pending().await, []);
    let (_, start) = talk(&hub, &mut runner, agent, "two").await;
    assert!(start.handover);
    run(&hub, agent, "/review").await;
    let (command, start) = next_start(&mut runner).await;
    assert_eq!((sent(&start), start.handover), (("/review", true), false));

    // Only now it turns out that the harness has lost the conversation.
    runner.fail(command, SESSION_LOST).await;
    assert_eq!(failure(&hub).await.as_deref(), Some("command_too_early"));
    assert_eq!(runner.pending().await, [], "nothing was sent");
    let (_, start) = talk(&hub, &mut runner, agent, "three").await;
    assert!(start.handover && start.session.is_none());
}

#[tokio::test]
async fn a_queued_command_fails_if_the_harness_changes_before_it() {
    let hub = hub();
    let (agent, mut runner, first) = working_agent(&hub).await;
    let command = run(&hub, agent, "/review").await;
    hub.write(move |tx| change_harness(tx, Caller::User, agent, ("codex", None), BTreeMap::new()))
        .await
        .unwrap();
    end(&mut runner, first, Outcome::Finished).await;
    assert_eq!(failure(&hub).await.as_deref(), Some("command_too_early"));
    assert_eq!(message_state(&hub, command).await, "failed");
    assert_eq!(runner.pending().await, []);
}

#[tokio::test]
async fn a_chat_is_named_after_what_a_command_does() {
    let hub = hub();
    let machine = hub.pair().await;
    for (text, name) in
        [("/code-review", "Code review"), ("/fix the login page", "Fix the login page"), ("/x\u{a0}", "X")]
    {
        let message = NewMessage { text: text.into(), command: AsCommand::Always, ..NewMessage::default() };
        let new = NewAgent { name: None, message: Some(message), ..new_agent(machine, "") };
        let made = hub.write(move |tx| create_agent(tx, Caller::User, new)).await.unwrap();
        let Attempted::Done(id) = made else { panic!("not allowed") };
        assert_eq!(load(&hub, id).await.name, name);
        let waiting = hub.read(move |connection| huxflux_agents::waiting_messages(connection, id)).await;
        assert_eq!(
            (waiting[0].text.as_str(), waiting[0].command),
            (text, true),
            "the user sees what they typed"
        );
    }
}

#[tokio::test]
async fn a_message_from_before_commands_is_still_text() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    send(&hub, Caller::User, agent, "/review", Delivery::NextTurn).await.unwrap();
    start(&mut runner, "/review").await;
    assert_eq!(said(&hub, agent).await, ["/review"]);
}
