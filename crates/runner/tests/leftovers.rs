//! What ends on the machine when the user is done with a chat.
#![cfg(unix)]

use huxflux_agents::{Activity, Archiving, Delivery, archive_agent, restore_agent, set_archiving};
use huxflux_kernel::{AgentId, TerminalId};
use huxflux_policy::Caller;
use huxflux_protocol::{Limits, OPEN_TERMINAL, OpenTerminal, RunsIn, Terminal, TerminalSize};
use huxflux_testkit::Port;
use tokio::time::{Duration, sleep};

use crate::{
    limits::said,
    processes::{Place, in_background, server},
    support::{Choice, FULL, LIMITED},
};

async fn place(choice: Choice) -> Place {
    let place = Place::new(choice, |_| {}).await;
    let settings = Archiving { archive_merged: false, stop_programs: true };
    place.machine.hub.write(move |tx| set_archiving(tx, Caller::User, settings)).await.unwrap();
    place
}

async fn archive(place: &Place, agent: AgentId) {
    place.machine.hub.write(move |tx| archive_agent(tx, Caller::User, agent)).await.unwrap();
}

async fn ends_with_the_chat(choice: Choice) {
    let place = place(choice).await;
    let (agent, other) = (place.machine.agent().await, place.machine.agent().await);
    let held = [Port::hold(), Port::hold()];
    let ports = held.each_ref().map(|held| held.address.port());
    for (agent, port) in [agent, other].into_iter().zip(ports) {
        said(&place.machine, agent, &in_background(&server(port))).await;
        place.until_serving(agent, port).await;
    }
    archive(&place, agent).await;
    place.until(agent, <[_]>::is_empty).await;
    let left = place.until_serving(other, ports[1]).await;
    place.stop(left.workspace, &left).await.unwrap();
}

#[tokio::test]
async fn what_the_agent_left_ends_and_other_chats_keep_theirs() {
    ends_with_the_chat(FULL).await;
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn what_an_agent_with_limits_left_ends_too() {
    ends_with_the_chat(LIMITED).await;
}

#[tokio::test]
async fn the_run_script_ends_and_an_open_terminal_stays() {
    let place = place(FULL).await;
    let agent = place.machine.agent().await;
    let limits = Limits::full(RunsIn::Machine);
    let typed = place.terminal(agent, limits.clone(), "sleep 3001").await;
    let (id, workspace) = (TerminalId::generate(), place.workspace(agent).await);
    let size = TerminalSize { columns: 80, rows: 24 };
    let script = Some("sleep 3002; true".into());
    let run = OpenTerminal { id, workspace, script, limits, size };
    place.ask::<Terminal>(OPEN_TERMINAL, &run).await.unwrap();
    place.until(agent, |found| found.len() == 2).await;
    archive(&place, agent).await;
    let left = place.until(agent, |found| found.len() == 1).await;
    assert_eq!(left[0].terminal, Some(typed.terminal));
    sleep(Duration::from_millis(500)).await;
    assert_eq!(place.of(agent).await.len(), 1);
}

#[tokio::test]
async fn a_turn_ends_first() {
    let place = place(FULL).await;
    let agent = place.machine.agent().await;
    place.machine.say(agent, "leave exec sleep 3003\nwait").await;
    place.until(agent, |found| found.len() == 1).await;
    archive(&place, agent).await;
    place.until(agent, <[_]>::is_empty).await;
    place.machine.until_activity(agent, Activity::Idle).await;
}

#[tokio::test]
async fn a_chat_that_works_again_keeps_its_programs() {
    let mut place = place(FULL).await;
    let agent = place.machine.agent().await;
    said(&place.machine, agent, "shell true").await;
    place.machine.cut().await;
    archive(&place, agent).await;
    place.machine.hub.write(move |tx| restore_agent(tx, Caller::User, agent)).await.unwrap();
    place.machine.send(agent, "leave exec sleep 3004", Delivery::NextTurn).await;
    place.machine.reconnect();
    place.machine.until_activity(agent, Activity::Idle).await;
    place.until(agent, |found| found.len() == 1).await;
    sleep(Duration::from_secs(1)).await;
    let left = place.of(agent).await;
    assert_eq!(left.len(), 1, "{left:?}");
    place.stop(left[0].workspace, &left[0]).await.unwrap();
}
