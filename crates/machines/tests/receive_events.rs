use crate::support::{event, hub};
use huxflux_kernel::{ErrorKind, SpoolId};
use huxflux_protocol::{CHROME_CHANGED, HubMessage};

#[tokio::test]
async fn an_event_sent_again_counts_once() {
    let hub = hub();
    let ((machine, _), spool) = (hub.pair("laptop").await, SpoolId::generate());
    let (mut link, _) = hub.connect(machine, spool, 0).await;
    link.say(event(1, "text")).await;
    assert_eq!(link.hear().await, HubMessage::Ack { last_event: 1 });

    let (mut link, last_event) = hub.connect(machine, spool, 1).await;
    assert_eq!(last_event, 1);
    link.say(event(1, "text")).await;
    assert_eq!(link.hear().await, HubMessage::Ack { last_event: 1 });
    link.say(event(4, "after dropped text")).await;
    assert_eq!(link.hear().await, HubMessage::Ack { last_event: 4 });
    assert_eq!(hub.seen().await, [1, 4]);
}

#[tokio::test]
async fn clients_hear_that_chrome_may_have_another_state() {
    let hub = hub();
    let (machine, _) = hub.pair("laptop").await;
    let (mut link, _) = hub.connect(machine, SpoolId::generate(), 0).await;
    link.say(event(1, CHROME_CHANGED)).await;
    link.hear().await;
    assert!(hub.event_kinds().await.contains(&"machine.chrome_changed".into()));
}

#[tokio::test]
async fn one_bad_event_does_not_block_the_rest() {
    let hub = hub();
    let (machine, _) = hub.pair("laptop").await;
    let (mut link, _) = hub.connect(machine, SpoolId::generate(), 0).await;
    for (seq, kind) in [(1, "text"), (2, "unacceptable"), (3, "text")] {
        link.say(event(seq, kind)).await;
    }
    while link.hear().await != (HubMessage::Ack { last_event: 3 }) {}
    assert_eq!(hub.seen().await, [1, 3]);
    assert!(hub.event_kinds().await.contains(&"machine.event_skipped".into()));
}

#[tokio::test]
async fn a_failure_in_the_hub_loses_nothing() {
    let hub = hub();
    let ((machine, _), spool) = (hub.pair("laptop").await, SpoolId::generate());
    let (link, _) = hub.connect(machine, spool, 0).await;
    link.say(event(1, "database broken")).await;
    assert_eq!(link.ended().await.unwrap_err().kind(), ErrorKind::Internal);
    assert_eq!(hub.seen().await, [0; 0]);
    let (_link, last_event) = hub.connect(machine, spool, 1).await;
    assert_eq!(last_event, 0, "the runner sends it again");
}
