use std::time::Duration;

use huxflux_crashes::{delete_crash, save_crash};
use huxflux_kernel::{CrashId, MachineId};
use huxflux_notifications::{News, QuietHours, Topic, Ways, alarm, choose, set_quiet_hours};
use huxflux_policy::Scope;
use huxflux_protocol::{CrashEnd, CrashReport, CrashedPart};
use jiff::Timestamp;

use crate::support::{MOMENT, User, World};

const CRASHED: Topic = Topic::News(News::Crashed);

async fn crashes(world: &World, machine: Option<MachineId>, part: CrashedPart) -> CrashId {
    let report = CrashReport {
        id: CrashId::generate(),
        part,
        plugin: None,
        computer: "desk".into(),
        at_ms: world.clock.now().as_millisecond(),
        version: "1".into(),
        system: "Linux".into(),
        ended: CrashEnd { code: None, signal: Some(9), text: "planted".into() },
        panic: None,
        lately: 1,
        log: vec!["planted".into()],
    };
    let id = report.id;
    world.run(move |tx| save_crash(tx, machine, report)).await;
    id
}

fn quiet(from: &str, to: &str, zone: &str) -> QuietHours {
    QuietHours { from: from.parse().unwrap(), to: to.parse().unwrap(), zone: zone.into() }
}

#[tokio::test]
async fn a_series_of_crashes_is_one_message_that_goes_when_the_reports_do() {
    let world = World::new().await;
    world.phone("one").await;
    world.run(|tx| set_quiet_hours(tx, User, Some(&quiet("01:00", "02:00", "Europe/Stockholm")))).await;
    let first = crashes(&world, None, CrashedPart::Hub).await;
    world.pass(MOMENT).await;
    assert_eq!(
        world.phones.heard("one"),
        ["Huxflux crashed and is running again: On desk, 1 Jan, 13:00. The report is in the app."]
    );
    world.pass(Duration::from_mins(10)).await;
    let second = crashes(&world, None, CrashedPart::Hub).await;
    world.pass(MOMENT).await;
    assert_eq!(world.phones.heard("one").len(), 0);
    world.run(move |tx| delete_crash(tx, User, first)).await;
    world.settle().await;
    assert_eq!(world.phones.heard("one").len(), 0, "one report is still there");
    world.run(move |tx| delete_crash(tx, User, second)).await;
    world.settle().await;
    assert_eq!(world.phones.heard("one"), ["(taken back)"]);
}

#[tokio::test]
async fn another_machine_is_told_about_with_the_name_that_the_user_gave_it() {
    let world = World::new().await;
    world.phone("one").await;
    let machine = world.hub.pair().await;
    for _ in 0..2 {
        crashes(&world, Some(machine), CrashedPart::Runner).await;
        world.pass(MOMENT).await;
    }
    assert_eq!(world.phones.heard("one").len(), 0);
    crashes(&world, Some(machine), CrashedPart::Runner).await;
    world.pass(MOMENT).await;
    let heard = world.phones.heard("one");
    assert!(heard[0].starts_with("Huxflux crashes again and again: On laptop, last "), "{heard:?}");
}

#[tokio::test]
async fn nobody_is_told_who_does_not_want_it() {
    let world = World::new().await;
    world.phone("one").await;
    world.run(|tx| choose(tx, User, Scope::Default, Some(CRASHED), Some(false))).await;
    crashes(&world, None, CrashedPart::Main).await;
    world.pass(MOMENT).await;
    assert_eq!(world.phones.heard("one").len(), 0);
    let prepared = world.hub.read(alarm).await;
    let now = world.clock.now();
    assert!(!prepared.send(&world.ways, "desk", 5, now).await.unwrap());
}

#[tokio::test]
async fn the_alarm_reaches_everyone_it_can_outside_quiet_hours() {
    let world = World::new().await;
    for name in ["one", "two"] {
        world.phone(name).await;
    }
    world.run(|tx| set_quiet_hours(tx, User, Some(&quiet("22:00", "07:00", "UTC")))).await;
    let prepared = world.hub.read(alarm).await;
    let text = serde_json::to_string(&prepared).unwrap();
    let prepared: huxflux_notifications::Alarm = serde_json::from_str(&text).unwrap();
    let at = |text: &str| text.parse::<Timestamp>().unwrap();
    let send = async |at| prepared.send(&world.ways, "desk", 5, at).await.unwrap();
    assert!(!send(at("2026-01-01T23:00:00Z")).await);
    assert_eq!(world.phones.heard("one").len(), 0);
    world.phones.fail([huxflux_notifications::Failure::Gone]);
    assert!(send(at("2026-01-01T12:00:00Z")).await, "one of them was told");
    for name in ["one", "two"] {
        let heard = world.phones.heard(name);
        assert!(
            heard[0].starts_with("Huxflux can't start on desk: 1 Jan, 12:00, after 5 tries."),
            "{heard:?}"
        );
    }
    let none = Ways::new(vec![]);
    assert!(!prepared.send(&none, "desk", 5, at("2026-01-01T12:00:00Z")).await.unwrap());
}
