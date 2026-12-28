#![expect(clippy::unwrap_used, clippy::expect_used, clippy::panic, reason = "a failed test should stop here")]

mod support;

use huxflux_kernel::ErrorKind;
use huxflux_machines::{authenticate, create_pairing_code, pair_machine};
use huxflux_policy::Caller;
use support::hub;

#[tokio::test]
async fn a_code_pairs_one_machine() {
    let hub = hub();
    let code = hub.write(|tx| create_pairing_code(tx, Caller::User)).await.unwrap().code;
    let typed = code.to_lowercase().replace('-', " ");
    let (id, token) = hub.write(move |tx| pair_machine(tx, &typed, " laptop ")).await.unwrap();

    let machine = hub.store.read(move |connection| authenticate(connection, &token)).await.unwrap();
    assert_eq!((machine.id, machine.name.as_str(), machine.connected), (id, "laptop", false));
    let wrong = hub.store.read(|connection| authenticate(connection, "huxflux_machine_00")).await;
    assert_eq!(wrong.unwrap_err().kind(), ErrorKind::Unauthenticated);

    let again = hub.write(move |tx| pair_machine(tx, &code, "other")).await;
    assert_eq!(again.unwrap_err().code(), "invalid_code");
}

#[tokio::test]
async fn a_wrong_name_does_not_use_up_the_code_but_time_does() {
    let hub = hub();
    let code = hub.write(|tx| create_pairing_code(tx, Caller::User)).await.unwrap().code;
    let first = code.clone();
    let unnamed = hub.write(move |tx| pair_machine(tx, &first, " ")).await;
    assert_eq!(unnamed.unwrap_err().code(), "invalid_name");

    hub.write(|tx| Ok(tx.connection().execute("UPDATE machines_pairing_codes SET expires_at_ms = 1", [])?))
        .await
        .unwrap();
    let expired = hub.write(move |tx| pair_machine(tx, &code, "laptop")).await;
    assert_eq!(expired.unwrap_err().code(), "invalid_code");
}
