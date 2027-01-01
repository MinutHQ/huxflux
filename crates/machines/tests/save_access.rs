use crate::support::hub;
use huxflux_kernel::SpoolId;
use huxflux_machines::check_access;
use huxflux_protocol::{
    AccessLevel, AccessWay, HubMessage, KnownAccess, MACHINE_ACCESS, RunnerEvent, RunnerMessage, RunsIn,
};

#[tokio::test]
async fn a_machine_that_can_not_limit_agents_says_what_to_do() {
    let hub = hub();
    let (machine, _) = hub.pair("laptop").await;
    let check = move |connection: &_| {
        Ok([
            (RunsIn::Machine, AccessLevel::Full),
            (RunsIn::Machine, AccessLevel::Limited),
            (RunsIn::LocalSandbox, AccessLevel::Full),
        ]
        .map(|(runs_in, level)| {
            check_access(connection, machine, runs_in, level).map_err(|error| error.to_string())
        }))
    };
    assert_eq!(hub.store.read(check).await.unwrap(), [Ok(()), Ok(()), Ok(())], "it has never connected");

    let (mut link, _) = hub.connect(machine, SpoolId::generate(), 0).await;
    let ways = vec![
        AccessWay {
            runs_in: RunsIn::Machine,
            level: AccessLevel::Full,
            problem: None,
            warning: None,
            browser_warning: None,
        },
        AccessWay {
            runs_in: RunsIn::Machine,
            level: AccessLevel::Limited,
            problem: Some("Install bubblewrap.".into()),
            warning: Some("Something stays open.".into()),
            browser_warning: None,
        },
    ];
    let data = serde_json::to_value(KnownAccess { ways: ways.clone() }).unwrap();
    for seq in [1, 2] {
        let event = RunnerEvent { seq, kind: MACHINE_ACCESS.into(), command: None, data: data.clone() };
        link.say(RunnerMessage::Event(event)).await;
        assert_eq!(link.hear().await, HubMessage::Ack { last_event: seq });
    }
    assert_eq!(hub.machine().await.access, ways);
    let kinds = hub.event_kinds().await;
    assert_eq!(kinds.iter().filter(|kind| *kind == "machine.access_changed").count(), 1);
    let [full, limited, sandbox] = hub.store.read(check).await.unwrap();
    assert_eq!(full, Ok(()));
    assert!(limited.unwrap_err().contains("Install bubblewrap."));
    assert!(sandbox.unwrap_err().contains("isn't a sandbox"));
}
