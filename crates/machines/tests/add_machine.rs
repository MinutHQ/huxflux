use crate::support::hub;
use huxflux_kernel::{AgentId, MachineId};
use huxflux_machines::{add_machine, authenticate, machines, renew_token};
use huxflux_policy::{Caller, Subject};

#[tokio::test]
async fn only_the_newest_token_of_a_machine_works() {
    let hub = hub();
    let agent = Caller::Agent(Subject { agent: AgentId::generate(), project: None });
    let refused = hub.write(move |tx| add_machine(tx, agent, "box")).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");

    let machine = hub.write(|tx| add_machine(tx, Caller::User, " box ")).await.unwrap();
    assert_eq!(hub.store.read(machines).await.unwrap()[0].name, "box");
    let old = hub.write(move |tx| renew_token(tx, machine)).await.unwrap();
    let new = hub.write(move |tx| renew_token(tx, machine)).await.unwrap();
    let known = hub.store.read(move |connection| authenticate(connection, new.reveal())).await.unwrap();
    assert_eq!(known.id, machine);
    let login = hub.store.read(move |connection| authenticate(connection, old.reveal())).await;
    assert_eq!(login.unwrap_err().code(), "unknown_machine");
    let missing = hub.write(|tx| renew_token(tx, MachineId::generate())).await;
    assert_eq!(missing.unwrap_err().code(), "machine_not_found");
}
