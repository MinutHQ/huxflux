use huxflux_crashes::{crash, crashes, save_crash};
use huxflux_protocol::{
    CRASH_REPORTED,
    CrashedPart::{Hub, Runner},
};

use crate::support::{MINUTE, World};

#[tokio::test]
async fn a_report_counts_once_and_crashes_soon_after_each_other_are_told_together() {
    let world = World::new();
    let first = world.report(Hub);
    for _ in 0..2 {
        let report = first.clone();
        world.hub.write(move |tx| save_crash(tx, None, report)).await.unwrap();
    }
    assert_eq!(world.told().await, [("laptop".into(), 1)]);
    for _ in 0..3 {
        world.clock.advance(50 * MINUTE);
        let report = world.report(Hub);
        world.hub.write(move |tx| save_crash(tx, None, report)).await.unwrap();
    }
    assert_eq!(world.told().await, [("laptop".into(), 4)], "one series, also over hours");
    world.clock.advance(61 * MINUTE);
    let report = world.report(Hub);
    world.hub.write(move |tx| save_crash(tx, None, report)).await.unwrap();
    assert_eq!(world.told().await.len(), 2, "a new problem");
    assert_eq!(world.hub.read(crashes).await.len(), 5);
    world.clock.advance(8 * 24 * 60 * MINUTE);
    assert_eq!(world.told().await, [], "nobody needs to hear that any more");
    assert_eq!(world.hub.events_about(&format!("crash:{}", first.id)).await, ["crash.reported"]);
}

#[tokio::test]
async fn a_runner_elsewhere_is_told_about_only_when_it_crashes_again_and_again() {
    let world = World::new();
    let (machine, _) = world.hub.pair_with_token().await;
    let mut runner = world.hub.connect(machine).await;
    for expected in [vec![], vec![], vec![("laptop".into(), 3)]] {
        runner.say(CRASH_REPORTED, &world.report(Runner)).await;
        assert_eq!(world.told().await, expected);
    }
    let all = world.hub.read(crashes).await;
    assert_eq!((all.len(), all[0].machine), (3, Some(machine)));
    let id = all[0].id;
    let whole = world.hub.read(move |connection| crash(connection, id)).await;
    assert_eq!(whole.report.log, ["the last line with [removed]"]);
}

#[tokio::test]
async fn a_machine_cannot_fill_the_hub_or_come_from_the_future() {
    let world = World::new();
    let (machine, _) = world.hub.pair_with_token().await;
    let mut runner = world.hub.connect(machine).await;
    let mut report = world.report(Runner);
    report.log = vec!["x".into(); 1000];
    runner.say(CRASH_REPORTED, &report).await;
    assert_eq!(world.hub.read(crashes).await, [], "it is skipped, and the next one still arrives");
    let mut report = world.report(Runner);
    report.at_ms = i64::MAX;
    runner.say(CRASH_REPORTED, &report).await;
    assert_eq!(world.hub.read(crashes).await[0].at_ms, world.clock.now().as_millisecond());
    for _ in 0..60 {
        runner.say(CRASH_REPORTED, &world.report(Runner)).await;
    }
    assert_eq!(world.hub.read(crashes).await.len(), 50);
}
