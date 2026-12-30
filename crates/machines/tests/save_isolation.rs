use crate::support::hub;
use huxflux_kernel::SpoolId;
use huxflux_machines::check_isolation;
use huxflux_protocol::{
    HubMessage, ISOLATION, Isolation, IsolationWay, KnownIsolation, RunnerEvent, RunnerMessage,
};

#[tokio::test]
async fn a_machine_that_can_not_limit_agents_says_what_to_do() {
    let hub = hub();
    let (machine, _) = hub.pair("laptop").await;
    let check = move |connection: &_| {
        Ok([Isolation::AsYou, Isolation::Restricted, Isolation::LocalSandbox].map(|isolation| {
            check_isolation(connection, machine, isolation).map_err(|error| error.to_string())
        }))
    };
    assert_eq!(hub.store.read(check).await.unwrap(), [Ok(()), Ok(()), Ok(())], "it has never connected");

    let (mut link, _) = hub.connect(machine, SpoolId::generate(), 0).await;
    let ways = vec![
        IsolationWay { isolation: Isolation::AsYou, problem: None },
        IsolationWay { isolation: Isolation::Restricted, problem: Some("Install bubblewrap.".into()) },
    ];
    let data = serde_json::to_value(KnownIsolation { ways: ways.clone() }).unwrap();
    for seq in [1, 2] {
        let event = RunnerEvent { seq, kind: ISOLATION.into(), command: None, data: data.clone() };
        link.say(RunnerMessage::Event(event)).await;
        assert_eq!(link.hear().await, HubMessage::Ack { last_event: seq });
    }
    assert_eq!(hub.machine().await.isolation, ways);
    let kinds = hub.event_kinds().await;
    assert_eq!(kinds.iter().filter(|kind| *kind == "machine.isolation_changed").count(), 1);
    let [as_you, restricted, sandbox] = hub.store.read(check).await.unwrap();
    assert_eq!(as_you, Ok(()));
    assert!(restricted.unwrap_err().contains("Install bubblewrap."));
    assert!(sandbox.unwrap_err().contains("doesn't offer"));
}
