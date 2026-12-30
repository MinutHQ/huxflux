use crate::support::{User, World, connection};
use huxflux_kernel::AgentId;
use huxflux_policy::{Caller, Subject};
use huxflux_trackers::{NewConnection, Sends, TrackerErrorKind, connect_tracker, signed_out};

use crate::support::Fault;

#[tokio::test]
async fn it_says_who_the_key_belongs_to_and_never_shows_it() {
    let world = World::new().await;
    assert_eq!(world.connection().await.person, None);
    world.settle().await;
    let connection = world.connection().await;
    assert_eq!((connection.person.as_deref(), connection.problem), (Some("Me"), None));
    assert_eq!(world.own.asked(), ["person"], "without filters there is nothing else to do");
    let trackers = world.trackers.clone();
    let overview = world.hub.read(move |connection| huxflux_trackers::overview(connection, &trackers)).await;
    let events = world.hub.store.events_after(0, 1000).await.unwrap();
    let shown = format!("{} {events:?} {overview:?}", serde_json::to_string(&overview).unwrap());
    assert!(shown.contains("tracker.changed") && !shown.contains("secret-key"));
}

#[tokio::test]
async fn a_wrong_key_waits_for_the_user() {
    let world = World::new().await;
    world.own.fail(&[Fault::Error(TrackerErrorKind::NotSignedIn)]);
    world.settle().await;
    let out = world.hub.read(signed_out).await;
    let out: Vec<_> = out.into_iter().map(|(id, tracker, _)| (id, tracker)).collect();
    assert_eq!(out, [(world.id, "own".to_owned())]);
    world.pass(crate::support::MINUTE).await;
    assert_eq!(world.hub.read(signed_out).await.len(), 0, "it was accepted later");
}

#[tokio::test]
async fn only_the_user_connects_a_tracker_that_the_hub_knows() {
    let world = World::new().await;
    let agent = Caller::Agent(Subject { agent: AgentId::generate(), project: None });
    let new = || connection(Vec::new(), Sends::default());
    let trackers = world.trackers.clone();
    let refused = world.run(move |tx| connect_tracker(tx, agent, &trackers, new())).await;
    assert_eq!(refused, Err("user_only"));
    let trackers = world.trackers.clone();
    let other = NewConnection { tracker: "other".into(), ..new() };
    let refused = world.run(move |tx| connect_tracker(tx, User, &trackers, other)).await;
    assert_eq!(refused, Err("unknown_tracker"));
}
