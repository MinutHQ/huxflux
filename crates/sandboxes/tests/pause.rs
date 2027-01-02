//! A sandbox in which nothing happens is paused, and whatever needs it wakes it.

use std::time::Duration;

use huxflux_kernel::{CommandId, MachineId, SandboxId};
use huxflux_machines::{machines, send_command, waiting_work};
use huxflux_policy::Caller;
use huxflux_protocol::{ANSWER, FOLLOW_CHANGES, SEND_INPUT, START_TURN, STOP_TURN};
use huxflux_sandboxes::{Saving, Stage, note_user, run_sandbox, set_pause, set_saving_for_all, wake_sandbox};
use huxflux_testkit::Runner;
use serde_json::Value;
use tokio::time::sleep;

use crate::support::World;

const MINUTE: i64 = 60_000;

/// One that runs, with its runner connected.
async fn running() -> (World, MachineId, Runner) {
    let world = World::cloud();
    world.kind.keep_files();
    world.serve();
    world.create(None).await;
    world.until(|all| all[0].is_running).await;
    let machine = world.come().await.0;
    let runner = world.hub.connect(machine).await;
    world.kind.asked();
    (world, machine, runner)
}

fn now(world: &World) -> i64 {
    world.hub.store.clock.now().as_millisecond()
}

/// Nothing happens for this long.
async fn wait(world: &World, minutes: u64) {
    world.kind.rest(Some(now(world)), Some(false));
    world.clock.advance(Duration::from_mins(minutes));
    world.look().await;
}

/// Long enough for the service to have looked.
async fn a_look(world: &World) {
    world.look().await;
    sleep(Duration::from_millis(100)).await;
}

async fn paused() -> (World, MachineId, Runner) {
    let (world, machine, runner) = running().await;
    wait(&world, 10).await;
    world.until(|all| all[0].stage == Stage::Paused && !all[0].is_running).await;
    world.kind.asked();
    (world, machine, runner)
}

async fn send(world: &World, machine: MachineId, kind: &'static str) -> CommandId {
    world.hub.write(move |tx| send_command(tx, machine, kind, Value::Null)).await.unwrap()
}

async fn come_back(world: &World) -> Runner {
    world.until(|all| all[0].stage == Stage::Waking && all[0].is_running).await;
    let machine = world.come().await.0;
    let runner = world.hub.connect(machine).await;
    world.until(|all| all[0].stage == Stage::Usual).await;
    runner
}

#[tokio::test]
async fn it_is_paused_after_ten_quiet_minutes_and_not_before() {
    let (world, machine, _runner) = running().await;
    let end = world.all().await[0].ends_at_ms.unwrap();
    wait(&world, 9).await;
    a_look(&world).await;
    assert_eq!((world.all().await[0].stage, world.kind.asked()), (Stage::Usual, vec![]));
    world.clock.advance(Duration::from_mins(1));
    world.look().await;
    let one = world.until(|all| all[0].stage == Stage::Paused && !all[0].is_running).await.remove(0);
    assert_eq!(world.kind.asked(), ["look", "copy", "stop"]);
    assert_eq!((one.is_wanted, one.is_saved, one.problem, one.at_risk), (false, true, None, None));
    assert_eq!((one.ends_at_ms, one.left_ms), (None, Some(end - now(&world))));
    let known = world.hub.read(machines).await;
    assert!(known.iter().any(|known| known.id == machine && known.asleep));
    world.clock.advance(Duration::from_hours(100));
    a_look(&world).await;
    assert_eq!(world.all().await[0].stage, Stage::Paused, "its time doesn't pass");
}

#[tokio::test]
async fn whatever_still_happens_or_is_not_known_keeps_it_awake() {
    let (world, machine, _runner) = running().await;
    let id = world.all().await[0].id;
    world.clock.advance(Duration::from_mins(20));
    for (quiet, still_runs) in [(None, Some(false)), (Some(0), Some(true)), (Some(0), None)] {
        world.kind.rest(quiet, still_runs);
        a_look(&world).await;
        assert_eq!(world.all().await[0].stage, Stage::Usual, "{quiet:?} {still_runs:?}");
    }
    world.kind.rest(Some(0), Some(true));
    let kinds = world.kinds();
    world.hub.write(move |tx| set_pause(tx, Caller::User, &kinds, id, None)).await.unwrap();
    world.kind.rest(Some(0), Some(false));
    a_look(&world).await;
    assert_eq!(world.all().await[0].stage, Stage::Usual, "the user turned it off");
    // Even something that would not wake it.
    send(&world, machine, FOLLOW_CHANGES).await;
    let kinds = world.kinds();
    world.hub.write(move |tx| set_pause(tx, Caller::User, &kinds, id, Some(10))).await.unwrap();
    a_look(&world).await;
    assert_eq!(world.all().await[0].stage, Stage::Usual, "it has something to do");
}

/// A service that has nothing left of one that stopped, so its work has to be on the hub.
async fn forgetful() -> (World, MachineId, Runner) {
    let world = World::cloud();
    world.serve();
    world.create(None).await;
    world.until(|all| all[0].is_running).await;
    let machine = world.come().await.0;
    let runner = world.hub.connect(machine).await;
    world.kind.asked();
    (world, machine, runner)
}

#[tokio::test]
async fn one_that_loses_its_files_is_paused_once_its_work_is_on_the_hub() {
    let (world, machine, _runner) = forgetful().await;
    wait(&world, 10).await;
    let one = world.until(|all| all[0].stage == Stage::Paused && !all[0].is_running).await.remove(0);
    assert_eq!(
        world.kind.asked(),
        ["save", "leave", "stop"],
        "in this order, or a message could go to the old place"
    );
    assert!(one.is_saved);
    send(&world, machine, START_TURN).await;
    let _new = come_back(&world).await;
    assert_eq!(world.kind.asked(), ["start new"], "its agents were told already");
}

#[tokio::test]
async fn without_a_copy_on_the_hub_it_stays_awake() {
    let (world, _, _runner) = forgetful().await;
    world.kind.keep_unsaved(Some("Too large."));
    wait(&world, 10).await;
    a_look(&world).await;
    a_look(&world).await;
    assert_eq!(world.all().await[0].stage, Stage::Usual);
    assert_eq!(world.kind.asked(), ["save"], "it isn't sent again at every look");
    world.clock.advance(Duration::from_mins(1));
    a_look(&world).await;
    assert_eq!(world.kind.asked(), ["save"]);

    let (world, _, _runner) = forgetful().await;
    let saving = Saving { on_delete: false, on_loss: false };
    world.hub.write(move |tx| set_saving_for_all(tx, Caller::User, saving)).await.unwrap();
    wait(&world, 60).await;
    a_look(&world).await;
    assert_eq!(
        (world.all().await[0].stage, world.kind.asked()),
        (Stage::Usual, vec![]),
        "the user wants no copies"
    );
}

#[tokio::test]
async fn one_that_ended_without_a_warning_starts_with_what_the_hub_has() {
    let (world, machine, _runner) = forgetful().await;
    world.kind.vanish();
    world.look().await;
    world.until(|all| all[0].is_running).await;
    a_look(&world).await;
    assert_eq!(world.kind.asked(), ["leave", "start new"]);
    let known = world.hub.read(machines).await;
    assert!(known.iter().any(|known| known.id == machine && known.asleep), "only a new runner gets its work");
}

#[tokio::test]
async fn work_that_comes_just_as_it_is_paused_is_done() {
    let (world, machine, mut runner) = running().await;
    world.kind.surprise(world.hub.store.clone());
    wait(&world, 10).await;
    assert_eq!(runner.next().await.kind, START_TURN);
    a_look(&world).await;
    assert_eq!((world.all().await[0].stage, world.kind.count()), (Stage::Usual, 1));
    assert!(!world.kind.asked().contains(&"stop".to_owned()));
    assert_eq!(world.hub.read(move |connection| waiting_work(connection, machine)).await, [START_TURN]);
}

#[tokio::test]
async fn work_that_comes_right_after_waits_for_the_new_runner_and_comes_once() {
    let (world, machine, mut old) = running().await;
    world.kind.never_stop(true);
    wait(&world, 10).await;
    world.until(|all| all[0].stage == Stage::Paused && all[0].problem.is_some()).await;
    let ids = [send(&world, machine, START_TURN).await, send(&world, machine, SEND_INPUT).await];
    world.until(|all| all[0].stage == Stage::Waking && all[0].is_wanted).await;
    old.reconnect(&world.hub).await;
    assert!(
        tokio::time::timeout(Duration::from_millis(200), old.next()).await.is_err(),
        "the old one got it"
    );
    assert!(!world.kind.asked().iter().any(|asked| asked.starts_with("start")), "two at once");

    world.kind.never_stop(false);
    world.look().await;
    while !world.kind.asked().contains(&"start new".to_owned()) {
        sleep(Duration::from_millis(5)).await;
    }
    let mut new = come_back(&world).await;
    assert_eq!([new.next().await.id, new.next().await.id], ids);
    assert!(tokio::time::timeout(Duration::from_millis(200), new.next()).await.is_err(), "it came twice");
}

#[tokio::test]
async fn two_that_wake_it_at_once_start_one() {
    let (world, machine, _old) = paused().await;
    let by_hand = world.hub.write(move |tx| wake_sandbox(tx, Caller::User, machine));
    let (first, second, third) =
        tokio::join!(send(&world, machine, ANSWER), by_hand, send(&world, machine, START_TURN));
    assert!(second.unwrap());
    let mut runner = come_back(&world).await;
    let mut came = [runner.next().await.id, runner.next().await.id];
    came.sort();
    let mut sent = [first, third];
    sent.sort();
    assert_eq!(came, sent);
    a_look(&world).await;
    assert_eq!(world.kind.asked(), ["start new"]);
}

#[tokio::test]
async fn a_hub_that_restarts_in_the_middle_goes_on() {
    let world = World::cloud();
    world.kind.keep_files();
    let first = world.serve();
    world.create(None).await;
    world.until(|all| all[0].is_running).await;
    let machine = world.come().await.0;
    let old = world.hub.connect(machine).await;
    world.kind.never_stop(true);
    wait(&world, 10).await;
    world.until(|all| all[0].stage == Stage::Paused && all[0].problem.is_some()).await;
    first.abort();
    drop(old);
    world.kind.never_stop(false);
    let second = world.serve();
    world.until(|all| all[0].stage == Stage::Paused && !all[0].is_running).await;

    world.kind.fail(Some("Out of order."));
    let sent = send(&world, machine, START_TURN).await;
    world.until(|all| all[0].stage == Stage::Waking && all[0].problem.is_some()).await;
    second.abort();
    world.kind.fail(None);
    world.serve();
    assert_eq!(come_back(&world).await.next().await.id, sent);
}

#[tokio::test]
async fn a_wake_that_fails_is_shown_and_loses_nothing() {
    let (world, machine, _old) = paused().await;
    world.kind.fail(Some("No room."));
    let sent = send(&world, machine, START_TURN).await;
    let all = world.until(|all| all[0].stage == Stage::Waking && all[0].problem.is_some()).await;
    assert!(all[0].problem.as_ref().unwrap().contains("No room."), "{all:?}");
    world.kind.fail(None);
    world.look().await;
    assert_eq!(come_back(&world).await.next().await.id, sent);
}

#[tokio::test]
async fn what_can_wait_and_what_the_user_stopped_wakes_nothing() {
    let (world, machine, _old) = paused().await;
    for kind in [FOLLOW_CHANGES, STOP_TURN] {
        send(&world, machine, kind).await;
    }
    a_look(&world).await;
    assert_eq!(world.all().await[0].stage, Stage::Paused);
    let id: SandboxId = world.all().await[0].id;
    world.hub.write(move |tx| run_sandbox(tx, Caller::User, id, false)).await.unwrap();
    send(&world, machine, START_TURN).await;
    assert!(!world.hub.write(move |tx| wake_sandbox(tx, Caller::User, machine)).await.unwrap());
    a_look(&world).await;
    let one = world.all().await.remove(0);
    assert_eq!((one.stage, one.is_wanted, world.kind.asked()), (Stage::Usual, false, vec![]));

    world.hub.write(move |tx| run_sandbox(tx, Caller::User, id, true)).await.unwrap();
    let all = world.until(|all| all[0].is_running).await;
    assert_eq!(all[0].ends_at_ms, Some(now(&world) + 240 * MINUTE), "its full time");
}

#[tokio::test]
async fn only_the_user_gives_it_its_full_time_again() {
    let (world, machine, _old) = paused().await;
    let left = world.all().await[0].left_ms.unwrap();
    assert_eq!(left, 230 * MINUTE);
    send(&world, machine, START_TURN).await;
    let mut runner = come_back(&world).await;
    let work = runner.next().await.id;
    runner.done(work, &()).await;
    assert_eq!(world.all().await[0].ends_at_ms, Some(now(&world) + left));
    wait(&world, 10).await;
    world.until(|all| all[0].stage == Stage::Paused && !all[0].is_running).await;
    assert_eq!(world.all().await[0].left_ms, Some(left - 10 * MINUTE));
    let work = move |tx: &mut huxflux_store::Tx<'_>| {
        send_command(tx, machine, START_TURN, Value::Null)?;
        note_user(tx, machine)
    };
    world.hub.write(work).await.unwrap();
    come_back(&world).await;
    assert_eq!(world.all().await[0].ends_at_ms, Some(now(&world) + 240 * MINUTE));
}
