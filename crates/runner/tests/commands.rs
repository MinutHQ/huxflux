//! Commands of the harness, from the list that a real program sends to the message that runs one.

use std::{collections::BTreeMap, time::Duration};

use crate::{
    files::with_files_and,
    support::{Machine, SOON, fake},
};
use huxflux_agents::{
    AsCommand, Delivery, NewMessage, change_harness, commands, send_message, waiting_messages,
};
use huxflux_harness::Harness;
use huxflux_kernel::AgentId;
use huxflux_policy::Caller;
use tokio::time::{sleep, timeout};

async fn write(machine: &Machine, to: AgentId, text: &str, command: AsCommand) {
    let new = NewMessage { text: text.into(), command, ..NewMessage::default() };
    machine.hub.write(move |tx| send_message(tx, Caller::User, to, new)).await.unwrap();
}

async fn run(machine: &Machine, to: AgentId, text: &str) {
    write(machine, to, text, AsCommand::Always).await;
}

async fn until_listed(machine: &Machine, agent: AgentId, wanted: &[&str]) {
    let listed = async || {
        let known = machine.hub.read(move |connection| commands(connection, agent)).await.commands;
        known.into_iter().map(|command| command.name).collect::<Vec<_>>()
    };
    let waiting = async {
        while listed().await != wanted {
            sleep(Duration::from_millis(5)).await;
        }
    };
    assert!(timeout(SOON, waiting).await.is_ok(), "{:?}, not {wanted:?}", listed().await);
}

fn finished() -> (String, Option<String>) {
    ("finished".into(), None)
}

fn failed(code: &str) -> (String, Option<String>) {
    ("failed".into(), Some(code.into()))
}

#[tokio::test]
async fn a_command_can_be_the_first_message() {
    let machine = Machine::start("commands", |_| {}).await;
    let agent = machine.agent().await;
    run(&machine, agent, " /review the diff").await;
    assert_eq!(machine.outcome(agent).await, finished());
    assert_eq!(machine.texts(agent).await, [" /review the diff", "ran /review the diff"]);
    until_listed(&machine, agent, &["review", "compact"]).await;
}

#[tokio::test]
async fn the_list_and_the_commands_survive_a_restart_of_the_runner() {
    let mut machine = Machine::start("commands", |_| {}).await;
    let agent = machine.agent().await;
    machine.say(agent, "say hi").await;
    machine.outcome(agent).await;
    until_listed(&machine, agent, &["review", "compact"]).await;
    machine.restart().await;
    write(&machine, agent, "/compact", AsCommand::IfKnown).await;
    assert_eq!(machine.outcome(agent).await, finished());
    assert_eq!(machine.texts(agent).await.pop().unwrap(), "ran /compact");
}

#[tokio::test]
async fn a_command_that_is_gone_is_never_sent_as_text() {
    let machine = Machine::start("commands", |_| {}).await;
    let agent = machine.agent().await;
    machine.say(agent, "commands compact\nwait").await;
    until_listed(&machine, agent, &["compact"]).await;
    run(&machine, agent, "/review").await;
    let waiting = machine.hub.read(move |connection| waiting_messages(connection, agent)).await;
    assert_eq!(waiting.len(), 1);
    machine.send(agent, "go", Delivery::ThisTurn).await;
    assert_eq!(machine.outcome(agent).await, failed("command_not_found"));
    assert_eq!(machine.texts(agent).await, ["commands compact\nwait", "go", "heard go"]);
    run(&machine, agent, "/compact").await;
    assert_eq!(machine.outcome(agent).await, finished(), "the program goes on");
    assert_eq!(machine.texts(agent).await.pop().unwrap(), "ran /compact");
}

#[tokio::test]
async fn an_agent_that_lists_nothing_has_no_commands() {
    let machine = Machine::start("", |_| {}).await;
    let agent = machine.agent().await;
    run(&machine, agent, "/review").await;
    assert_eq!(machine.outcome(agent).await, failed("command_not_found"));
    assert_eq!(machine.texts(agent).await, [""; 0]);
}

#[tokio::test]
async fn text_that_only_looks_like_a_command_is_read() {
    let machine = Machine::start("commands", |_| {}).await;
    let agent = machine.agent().await;
    machine.say(agent, "wait").await;
    machine.until_activity(agent, huxflux_agents::Activity::Working).await;
    machine.send(agent, "/compact", Delivery::ThisTurn).await;
    machine.outcome(agent).await;
    let heard = machine.texts(agent).await.pop().unwrap();
    assert_eq!(heard, "heard (This is text, not a command.)\n\n/compact");
    write(&machine, agent, "/home/me is full", AsCommand::IfKnown).await;
    machine.outcome(agent).await;
    assert_eq!(machine.texts(agent).await.pop().unwrap(), "read /home/me is full");
}

#[tokio::test]
async fn another_harness_has_its_own_and_runs_no_old_ones() {
    let (machine, _) = with_files_and("commands", 0, |setup| {
        let other = serde_json::to_string(&[fake("other", "fewer-commands")]).unwrap();
        setup.harnesses.add(&other).unwrap();
    })
    .await;
    let agent = machine.agent().await;
    run(&machine, agent, "/review @/etc/x").await;
    machine.outcome(agent).await;
    let change = move |tx: &mut huxflux_store::Tx<'_>| {
        change_harness(tx, Caller::User, agent, ("other", None), BTreeMap::new())
    };
    machine.hub.write(change).await.unwrap();
    machine.say(agent, "before").await;
    assert_eq!(machine.outcome(agent).await, finished());
    let read = machine.texts(agent).await.pop().unwrap();
    assert!(
        read.starts_with("Earlier in this conversation") && read.contains("User:\n/review @ /etc/x"),
        "{read}"
    );
    until_listed(&machine, agent, &["compact"]).await;
    run(&machine, agent, "/review").await;
    assert_eq!(machine.outcome(agent).await, failed("command_not_found"));
}

#[tokio::test]
async fn skills_are_known_by_their_folder() {
    let (machine, _) = with_files_and("commands", 0, |setup| {
        let skilled = Harness { skills: Some(".fake/skills".into()), ..fake("skilled", "commands") };
        setup.harnesses.add(&serde_json::to_string(&[skilled]).unwrap()).unwrap();
    })
    .await;
    let mine = machine.setup.user_home.join(".fake/skills/review");
    tokio::fs::create_dir_all(mine).await.unwrap();
    for (harness, skills) in [("fake", vec![]), ("skilled", vec!["review"])] {
        let agent = machine.agent().await;
        let change = move |tx: &mut huxflux_store::Tx<'_>| {
            change_harness(tx, Caller::User, agent, (harness, None), BTreeMap::new())
        };
        if harness != "fake" {
            machine.hub.write(change).await.unwrap();
        }
        machine.say(agent, "hello").await;
        machine.outcome(agent).await;
        until_listed(&machine, agent, &["review", "compact"]).await;
        let known = machine.hub.read(move |connection| commands(connection, agent)).await.commands;
        let found: Vec<_> = known.iter().filter(|one| one.is_skill).map(|one| one.name.as_str()).collect();
        assert_eq!(found, skills);
    }
}
