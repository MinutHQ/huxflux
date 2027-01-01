use huxflux_crashes::{crash, crashes, delete_crash, save_crash};
use huxflux_kernel::{AgentId, CrashId};
use huxflux_policy::{Caller, Subject};
use huxflux_protocol::{
    CRASH_REPORTED,
    CrashedPart::{Hub, Runner},
    FORGET_CRASH, ForgetCrash,
};

use crate::support::World;

#[tokio::test]
async fn a_deleted_report_stays_away_and_nobody_is_told() {
    let world = World::new();
    let report = world.report(Hub);
    let (id, again) = (report.id, report.clone());
    world.hub.write(move |tx| save_crash(tx, None, report)).await.unwrap();
    let agent = Caller::Agent(Subject { agent: AgentId::generate(), project: None });
    let error = world.hub.write(move |tx| delete_crash(tx, agent, id)).await.unwrap_err();
    assert_eq!(error.code(), "user_only");
    world.hub.write(move |tx| delete_crash(tx, Caller::User, id)).await.unwrap();
    world.hub.write(move |tx| save_crash(tx, None, again)).await.unwrap();
    assert_eq!(world.hub.read(crashes).await, []);
    assert_eq!(world.told().await, []);
    for id in [id, CrashId::generate()] {
        let error = world.hub.write(move |tx| delete_crash(tx, Caller::User, id)).await.unwrap_err();
        assert_eq!(error.code(), "crash_not_found");
        assert!(world.hub.store.read(move |connection| crash(connection, id)).await.is_err());
    }
    let events = world.hub.events_about(&format!("crash:{id}")).await;
    assert_eq!(events, ["crash.reported", "crash.deleted"]);
}

#[tokio::test]
async fn the_machine_deletes_it_too() {
    let world = World::new();
    let (machine, _) = world.hub.pair_with_token().await;
    let mut runner = world.hub.connect(machine).await;
    let report = world.report(Runner);
    let id = report.id;
    runner.say(CRASH_REPORTED, &report).await;
    world.hub.write(move |tx| delete_crash(tx, Caller::User, id)).await.unwrap();
    let (_, forget) = runner.expect::<ForgetCrash>(FORGET_CRASH).await;
    assert_eq!(forget.id, id);
}
