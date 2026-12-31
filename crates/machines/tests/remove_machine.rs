use std::time::Duration;

use crate::support::hub;
use huxflux_kernel::{AgentId, SpoolId};
use huxflux_machines::{Ended, authenticate, remove_machine};
use huxflux_policy::{Caller, Subject};

#[tokio::test]
async fn a_removed_machine_is_cut_off() {
    let hub = hub();
    let (machine, token) = hub.pair("laptop").await;
    let (link, _) = hub.connect(machine, SpoolId::generate(), 0).await;
    let agent = Caller::Agent(Subject { agent: AgentId::generate(), project: None });
    let refused = hub.write(move |tx| remove_machine(tx, agent, machine)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");

    hub.write(move |tx| remove_machine(tx, Caller::User, machine)).await.unwrap();
    assert_eq!(link.ended().await.unwrap(), Ended::Removed);
    let login = hub.store.read(move |connection| authenticate(connection, &token)).await;
    assert_eq!(login.unwrap_err().code(), "unknown_machine");
    let again = hub.write(move |tx| remove_machine(tx, Caller::User, machine)).await;
    assert_eq!(again.unwrap_err().code(), "machine_not_found");
}

#[tokio::test]
async fn a_removed_machine_is_cut_off_before_it_says_anything() {
    let mut hub = hub();
    hub.timing.patience = Duration::from_secs(2);
    let (machine, _) = hub.pair("laptop").await;
    let link = hub.open(machine);
    tokio::task::yield_now().await;
    hub.write(move |tx| remove_machine(tx, Caller::User, machine)).await.unwrap();
    assert_eq!(link.ended().await.unwrap(), Ended::Removed);
}
