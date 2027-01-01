//! How long the program of an idle agent stays, which depends on what the agent left running.
#![cfg(unix)]

use std::time::Duration;

use huxflux_agents::{Activity, Delivery};
use huxflux_kernel::AgentId;
use huxflux_protocol::RunningProcess;
use huxflux_testkit::Port;
use tokio::time::{Instant, sleep, sleep_until, timeout};

use crate::{
    limits::said,
    processes::{Place, runs, server, state},
    support::{Choice, FULL, LIMITED, SOON},
};

/// Several times as long as it may be idle.
const LONG: Duration = Duration::from_secs(2);

async fn place(choice: Choice) -> Place {
    Place::new(choice, |setup| setup.idle = Duration::from_millis(300)).await
}

/// Two numbers that this computer knows of something that the agent runs now: that itself, and the agent's program.
async fn left(place: &Place, agent: AgentId, step: &str, name: &str) -> (String, String) {
    said(&place.machine, agent, step).await;
    let found = place.until(agent, |found| found.iter().any(|one| one.command.contains(name))).await;
    let one = found.iter().find(|one| one.command.contains(name)).unwrap();
    let pid = pid_of(one);
    (pid.clone(), program_above(&pid))
}

fn pid_of(one: &RunningProcess) -> String {
    u32::from_str_radix(one.id.split_once('-').unwrap().1, 16).unwrap().to_string()
}

/// The one that this test program started.
fn program_above(pid: &str) -> String {
    let (own, mut at) = (std::process::id().to_string(), pid.to_owned());
    loop {
        let (parent, _) = state(&at);
        assert_ne!(parent, "", "{pid} is not below this test");
        if parent == own {
            return at;
        }
        at = parent;
    }
}

async fn until_ended(program: &str) {
    let waiting = async {
        while runs(program) {
            sleep(Duration::from_millis(10)).await;
        }
    };
    assert!(timeout(SOON, waiting).await.is_ok(), "nothing holds {program} any more");
}

async fn stays_until_it_is_done(choice: Choice) {
    let place = place(choice).await;
    let agent = place.machine.agent().await;
    let began = Instant::now();
    // It listens on nothing.
    let work = "leave sleep 2.5; echo done > result; sleep 0.5";
    let (work, program) = left(&place, agent, work, "sleep").await;
    sleep_until(began + LONG).await;
    assert_eq!((runs(&work), runs(&program)), (true, true), "the work, and the agent's own program");
    until_ended(&program).await;
    assert_eq!(said(&place.machine, agent, "shell cat result").await, "done\n[0]");
}

#[tokio::test]
async fn an_idle_agent_stays_until_its_work_is_done() {
    stays_until_it_is_done(FULL).await;
}

#[tokio::test]
async fn an_idle_agent_with_limits_stays_until_its_work_is_done() {
    stays_until_it_is_done(LIMITED).await;
}

/// The agent talks with the first one, and never asks how the second one ended.
async fn helpers_and_zombies_hold_nothing(choice: Choice) {
    let place = place(choice).await;
    let (agent, other) = (place.machine.agent().await, place.machine.agent().await);
    let (of_other, program_of_other) = left(&place, other, "leave exec sleep 60", "sleep 60").await;
    let (work, program) = left(&place, agent, "helper cat\nleave sleep 3.75", "sleep 3.75").await;
    let only_work = |found: &[RunningProcess]| found.len() == 1 && found[0].command == "sleep 3.75";
    place.until(agent, only_work).await;
    assert!(runs(&work) && runs(&program));
    until_ended(&program).await;
    place.until(agent, <[_]>::is_empty).await;
    assert!(runs(&of_other) && runs(&program_of_other), "each agent has its own work");
}

#[tokio::test]
async fn helpers_and_zombies_do_not_hold_an_idle_agent() {
    helpers_and_zombies_hold_nothing(FULL).await;
}

#[tokio::test]
async fn helpers_and_zombies_do_not_hold_an_idle_agent_with_limits() {
    helpers_and_zombies_hold_nothing(LIMITED).await;
}

#[tokio::test]
async fn the_idle_time_begins_when_nothing_runs_any_more() {
    const BEFORE: Duration = Duration::from_secs(1);
    const IDLE: Duration = Duration::from_secs(4);
    let place = Place::new(FULL, |setup| setup.idle = IDLE).await;
    let agent = place.machine.agent().await;
    let held = Port::hold();
    let port = held.address.port();
    let began = Instant::now();
    let work = format!("leave sleep {}; exec {}", BEFORE.as_secs(), server(port));
    said(&place.machine, agent, &work).await;
    let shown = place.until_serving(agent, port).await;
    let program = program_above(&pid_of(&shown));
    // The runner looks only now and then, and what it never saw doesn't count.
    timeout(SOON, place.until_news(agent, 1)).await.expect("the runner sees the server");
    place.stop(shown.workspace, &shown).await.unwrap();
    until_ended(&program).await;
    assert!(began.elapsed() >= BEFORE + IDLE, "it was idle since its turn, and not since its work");
}

#[tokio::test]
async fn what_runs_long_for_an_idle_agent_gets_a_notice_and_goes_on() {
    let place = Place::new(FULL, |setup| setup.notice = Duration::from_secs(1)).await;
    let agent = place.machine.agent().await;
    place.machine.say(agent, "leave exec sleep 3000\nwait").await;
    // The first one can be a program of the shell that is gone at once.
    place.until(agent, |found| found.len() == 1).await;
    // Longer than it takes to get a notice.
    sleep(Duration::from_secs(2)).await;
    let working = place.of(agent).await;
    assert_eq!((working[0].agent_idle_since_ms, working[0].left_running), (None, false));
    place.machine.send(agent, "go on", Delivery::ThisTurn).await;
    place.machine.until_activity(agent, Activity::Idle).await;
    let noticed = place.until(agent, |found| found[0].left_running).await;
    assert_eq!(noticed[0].id, working[0].id);
    assert!(noticed[0].agent_idle_since_ms.unwrap() >= noticed[0].started_at_ms + 2000);
    place.stop(noticed[0].workspace, &noticed[0]).await.unwrap();
    assert_eq!(place.of(agent).await, []);
}
