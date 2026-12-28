#![expect(clippy::unwrap_used, clippy::expect_used, clippy::panic, reason = "a failed test should stop here")]

mod support;

use huxflux_kernel::SpoolId;
use huxflux_machines::{Ended, disconnect_all};
use support::hub;

#[tokio::test]
async fn a_closed_connection_is_shown_at_once() {
    let hub = hub();
    let (machine, _) = hub.pair("laptop").await;
    let (link, _) = hub.connect(machine, SpoolId::generate(), 0).await;
    let support::Link { sender, receiver: _receiver, served } = link;
    drop(sender);
    assert_eq!(served.await.unwrap().unwrap(), Ended::Closed);
    assert!(!hub.machine().await.connected);
    assert_eq!(hub.event_kinds().await, ["machine.paired", "machine.connected", "machine.disconnected"]);
}

#[tokio::test]
async fn nothing_is_connected_after_a_hub_crash() {
    let hub = hub();
    let (machine, _) = hub.pair("laptop").await;
    let (link, _) = hub.connect(machine, SpoolId::generate(), 0).await;
    link.served.abort();
    assert!(hub.machine().await.connected);
    for _ in 0..2 {
        hub.write(disconnect_all).await.unwrap();
    }
    assert!(!hub.machine().await.connected);
    let kinds = hub.event_kinds().await;
    assert_eq!(kinds.iter().filter(|kind| *kind == "machine.disconnected").count(), 1);
}
