#![expect(clippy::unwrap_used, clippy::expect_used, clippy::panic, reason = "a failed test should stop here")]

mod support;

use std::time::Duration;

use huxflux_kernel::SpoolId;
use huxflux_machines::Ended;
use huxflux_protocol::{HubMessage, RunnerMessage};
use support::{event, hello, hub};

#[tokio::test]
async fn the_hub_shows_the_machine_as_connected() {
    let hub = hub();
    let (machine, _) = hub.pair("laptop").await;
    let (_link, last_event) = hub.connect(machine, SpoolId::generate(), 0).await;
    assert_eq!(last_event, 0);
    let saved = hub.machine().await;
    assert!(saved.connected);
    assert_eq!(saved.version.as_deref(), Some("1.2.3"));
}

#[tokio::test]
async fn a_lost_buffer_is_noticed() {
    let hub = hub();
    let (machine, _) = hub.pair("laptop").await;
    let (mut link, _) = hub.connect(machine, SpoolId::generate(), 0).await;
    link.say(event(5, "text")).await;
    assert_eq!(link.hear().await, HubMessage::Ack { last_event: 5 });
    let (mut link, last_event) = hub.connect(machine, SpoolId::generate(), 0).await;
    assert_eq!(last_event, 0);
    link.say(event(1, "text")).await;
    assert_eq!(link.hear().await, HubMessage::Ack { last_event: 1 });
    assert_eq!(hub.seen().await, [5, 1]);
}

#[tokio::test]
async fn a_new_connection_replaces_the_old_one() {
    let hub = hub();
    let ((machine, _), spool) = (hub.pair("laptop").await, SpoolId::generate());
    let (old, _) = hub.connect(machine, spool, 0).await;
    let (mut new, _) = hub.connect(machine, spool, 0).await;
    old.sender.send(event(1, "from the old connection")).await.ok();
    assert_eq!(old.ended().await.unwrap(), Ended::Replaced);
    assert!(hub.machine().await.connected, "the old connection must not mark the new one as gone");

    new.say(event(1, "from the new connection")).await;
    assert_eq!(new.hear().await, HubMessage::Ack { last_event: 1 });
    assert_eq!(hub.seen().await, [1]);
}

#[tokio::test]
async fn an_event_that_crosses_the_replacement_is_refused() {
    let hub = hub();
    let ((machine, _), spool) = (hub.pair("laptop").await, SpoolId::generate());
    let (old, _) = hub.connect(machine, spool, 0).await;
    let (release, held) = tokio::sync::oneshot::channel::<()>();
    let store = hub.store.clone();
    let busy = tokio::spawn(async move { store.write(move |_| Ok(held.blocking_recv().ok())).await });
    let pause = || tokio::time::sleep(Duration::from_millis(50));
    pause().await;

    let mut new = hub.open(machine);
    new.say(RunnerMessage::Hello(hello(spool, 1))).await;
    pause().await;
    old.say(event(1, "sent before the old connection knew")).await;
    pause().await;
    release.send(()).unwrap();

    busy.await.unwrap().unwrap();
    assert_eq!(new.hear().await, HubMessage::Welcome { last_event: 0 });
    assert_eq!(old.ended().await.unwrap(), Ended::Replaced);
    assert_eq!(hub.seen().await, [0; 0]);
}

#[tokio::test]
async fn others_are_refused_with_a_reason() {
    let hub = hub();
    let (machine, _) = hub.pair("laptop").await;
    let mut link = hub.open(machine);
    let mut newer = hello(SpoolId::generate(), 0);
    newer.protocol += 1;
    link.say(RunnerMessage::Hello(newer)).await;
    assert!(matches!(link.hear().await, HubMessage::Refused { code, .. } if code == "unsupported_protocol"));
    assert_eq!(link.ended().await.unwrap(), Ended::Refused("unsupported_protocol"));

    let link = hub.open(machine);
    link.say(event(1, "text")).await;
    assert_eq!(link.ended().await.unwrap(), Ended::Refused("hello_expected"));
    assert!(!hub.machine().await.connected);
}

#[tokio::test]
async fn a_silent_runner_is_disconnected_but_an_idle_one_is_not() {
    let mut hub = hub();
    hub.timing.ping = Duration::from_millis(20);
    hub.timing.silence = Duration::from_millis(200);
    let (machine, _) = hub.pair("laptop").await;
    let (mut link, _) = hub.connect(machine, SpoolId::generate(), 0).await;
    for _ in 0..20 {
        assert_eq!(link.receiver.recv().await, Some(HubMessage::Ping));
        link.say(RunnerMessage::Pong).await;
    }
    assert!(hub.machine().await.connected);
    assert_eq!(link.ended().await.unwrap(), Ended::Silent);
    assert!(!hub.machine().await.connected);
}
