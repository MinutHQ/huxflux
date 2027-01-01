use huxflux_kernel::SpoolId;
use huxflux_machines::hide_browser_warning;
use huxflux_policy::Caller;
use huxflux_protocol::{
    AccessLevel, AccessWay, KnownAccess, MACHINE_ACCESS, RunnerEvent, RunnerMessage, RunsIn,
};

use crate::{
    accounts::agent,
    support::{Link, hub},
};

async fn report(link: &mut Link, seq: u64, warning: &str) {
    let way = AccessWay {
        runs_in: RunsIn::Machine,
        level: AccessLevel::Limited,
        problem: None,
        warning: None,
        browser_warning: Some(warning.into()),
    };
    let data = serde_json::to_value(KnownAccess { ways: vec![way] }).unwrap();
    let event = RunnerEvent { seq, kind: MACHINE_ACCESS.into(), command: None, data };
    link.say(RunnerMessage::Event(event)).await;
    link.hear().await;
}

#[tokio::test]
async fn the_user_sees_it_once_and_never_again() {
    let hub = hub();
    let (machine, _) = hub.pair("mac").await;
    let (mut link, _) = hub.connect(machine, SpoolId::generate(), 0).await;
    report(&mut link, 1, "Weaker").await;
    let refused = hub.write(move |tx| hide_browser_warning(tx, agent())).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    assert_eq!(hub.machine().await.access[0].browser_warning.as_deref(), Some("Weaker"));

    for _ in 0..2 {
        hub.write(move |tx| hide_browser_warning(tx, Caller::User)).await.unwrap();
    }
    assert_eq!(hub.machine().await.access[0].browser_warning, None);
    let hidden = hub.event_kinds().await.into_iter().filter(|kind| kind == "machine.browser_warning_hidden");
    assert_eq!(hidden.count(), 1);
    report(&mut link, 2, "Weaker, in other words").await;
    assert_eq!(hub.machine().await.access[0].browser_warning, None);
}
