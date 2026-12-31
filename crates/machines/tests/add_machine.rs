use crate::support::hub;
use huxflux_kernel::{AgentId, MachineId, Token};
use huxflux_machines::{
    add_machine, authenticate, create_machine_code, machines, pair_machine, renew_token, waits_for_runner,
};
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

#[tokio::test]
async fn a_code_for_a_machine_works_once_and_not_forever() {
    let hub = hub();
    let machine = hub.write(|tx| add_machine(tx, Caller::User, "box")).await.unwrap();
    let old = hub.write(move |tx| create_machine_code(tx, machine)).await.unwrap();
    let new = hub.write(move |tx| create_machine_code(tx, machine)).await.unwrap();
    assert!(hub.store.read(move |connection| waits_for_runner(connection, machine)).await.unwrap());
    let pair = |code: &Token| {
        let code = code.reveal().to_owned();
        hub.write(move |tx| pair_machine(tx, &code, "other"))
    };
    assert_eq!(pair(&old).await.unwrap_err().code(), "invalid_code", "a newer one replaced it");
    let (paired, token) = pair(&new).await.unwrap();
    let known = hub.store.read(move |connection| authenticate(connection, &token)).await.unwrap();
    assert_eq!((paired, known.id, known.name.as_str()), (machine, machine, "box"));
    assert_eq!(pair(&new).await.unwrap_err().code(), "invalid_code");
    assert!(!hub.store.read(move |connection| waits_for_runner(connection, machine)).await.unwrap());
}
