//! How long the program of an idle agent stays, which depends on what the agent left running.
#![cfg(target_os = "linux")]

use std::time::Duration;

use huxflux_agents::{Activity, Delivery};
use huxflux_kernel::AgentId;
use huxflux_protocol::{Isolation, RunningProcess};
use huxflux_testkit::Port;
use tokio::time::{Instant, sleep, sleep_until, timeout};

use crate::{
    limits::said,
    processes::{Place, runs, server},
    support::SOON,
};

/// Several times as long as it may be idle.
const LONG: Duration = Duration::from_secs(2);

async fn place(isolation: Isolation) -> Place {
    Place::new(isolation, |setup| setup.idle = Duration::from_millis(300)).await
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

fn parent(pid: &str) -> String {
    #[expect(clippy::disallowed_methods, reason = "the system makes this file up in memory")]
    let state = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap();
    state.rsplit_once(") ").unwrap().1.split(' ').nth(1).unwrap().to_owned()
}

/// The one that this test program started.
fn program_above(pid: &str) -> String {
    let (own, mut at) = (std::process::id().to_string(), pid.to_owned());
    while parent(&at) != own {
        at = parent(&at);
    }
    at
}

async fn until_ended(program: &str) {
    let waiting = async {
        while runs(program) {
            sleep(Duration::from_millis(10)).await;
        }
    };
    assert!(timeout(SOON, waiting).await.is_ok(), "nothing holds {program} any more");
}

async fn stays_until_it_is_done(isolation: Isolation) {
    let place = place(isolation).await;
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
    stays_until_it_is_done(Isolation::AsYou).await;
}

#[tokio::test]
async fn an_idle_agent_with_limits_stays_until_its_work_is_done() {
    stays_until_it_is_done(Isolation::Restricted).await;
}

/// The agent talks with the first one, and never asks how the second one ended.
async fn helpers_and_zombies_hold_nothing(isolation: Isolation) {
    let place = place(isolation).await;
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
    helpers_and_zombies_hold_nothing(Isolation::AsYou).await;
}

#[tokio::test]
async fn helpers_and_zombies_do_not_hold_an_idle_agent_with_limits() {
    helpers_and_zombies_hold_nothing(Isolation::Restricted).await;
}

#[tokio::test]
async fn the_idle_time_begins_when_nothing_runs_any_more() {
    let place = Place::new(Isolation::AsYou, |setup| setup.idle = Duration::from_secs(3)).await;
    let agent = place.machine.agent().await;
    let held = Port::hold();
    let port = held.address.port();
    said(&place.machine, agent, &format!("leave {}", server(port))).await;
    let ended = Instant::now();
    let shown = place.until_serving(agent, port).await;
    let program = program_above(&pid_of(&shown));
    sleep_until(ended + Duration::from_millis(2200)).await;
    place.stop(shown.workspace, &shown).await.unwrap();
    sleep_until(ended + Duration::from_millis(3600)).await;
    assert!(runs(&program), "three seconds after its turn, but not after its work");
    until_ended(&program).await;
}

#[tokio::test]
async fn what_runs_long_for_an_idle_agent_gets_a_notice_and_goes_on() {
    let place = Place::new(Isolation::AsYou, |setup| setup.notice = Duration::from_secs(1)).await;
    let agent = place.machine.agent().await;
    place.machine.say(agent, "leave exec sleep 3000\nwait").await;
    let found = place.until(agent, |found| found.len() == 1).await;
    // Longer than it takes to get a notice.
    sleep(Duration::from_secs(2)).await;
    let working = place.of(agent).await;
    assert_eq!((working[0].agent_idle_since_ms, working[0].left_running), (None, false));
    place.machine.send(agent, "go on", Delivery::ThisTurn).await;
    place.machine.until_activity(agent, Activity::Idle).await;
    let noticed = place.until(agent, |found| found[0].left_running).await;
    assert_eq!(noticed[0].id, found[0].id);
    assert!(noticed[0].agent_idle_since_ms.unwrap() >= noticed[0].started_at_ms + 2000);
    place.stop(noticed[0].workspace, &noticed[0]).await.unwrap();
    assert_eq!(place.of(agent).await, []);
}
