#![expect(clippy::unwrap_used, clippy::expect_used, clippy::panic, reason = "a failed test should stop here")]

mod support;

use huxflux_kernel::SpoolId;
use huxflux_protocol::{HARNESSES, HubMessage, KnownHarness, KnownHarnesses, RunnerEvent, RunnerMessage};
use support::hub;

fn report(seq: u64, installed: bool) -> RunnerMessage {
    let claude = KnownHarness {
        name: "claude".into(),
        title: "Claude".into(),
        installed,
        install: Some("get it".into()),
        sign_in: None,
    };
    let data = serde_json::to_value(KnownHarnesses { harnesses: vec![claude] }).unwrap();
    RunnerMessage::Event(RunnerEvent { seq, kind: HARNESSES.into(), command: None, data })
}

#[tokio::test]
async fn the_newest_report_is_kept_and_only_a_change_is_news() {
    let hub = hub();
    let (machine, _) = hub.pair("laptop").await;
    assert_eq!(hub.machine().await.harnesses, []);
    let (mut link, _) = hub.connect(machine, SpoolId::generate(), 0).await;
    for (seq, installed, news) in [(1, false, 1), (2, false, 1), (3, true, 2)] {
        link.say(report(seq, installed)).await;
        assert_eq!(link.hear().await, HubMessage::Ack { last_event: seq });
        assert_eq!(hub.machine().await.harnesses[0].installed, installed);
        let kinds = hub.event_kinds().await;
        assert_eq!(kinds.iter().filter(|kind| *kind == "machine.harnesses_changed").count(), news);
    }
    assert_eq!(hub.seen().await, [1, 2, 3], "later features see it too");
}
