#![expect(clippy::unwrap_used, reason = "a failed test should stop here")]

mod support;

use huxflux_access::{Device, authenticate_client, pair_client};
use support::hub;

#[tokio::test]
async fn a_code_adds_one_client() {
    let hub = hub();
    let code = hub.code(Device::Client).await;
    let first = code.clone();
    let unnamed = hub.write(move |tx| pair_client(tx, &first, " ")).await;
    assert_eq!(unnamed.unwrap_err().code(), "invalid_name");

    let again = code.clone();
    let (id, token) = hub.write(move |tx| pair_client(tx, &code, "phone")).await.unwrap();
    let client = hub.store.read(move |connection| authenticate_client(connection, &token)).await.unwrap();
    assert_eq!((client.id, client.name.as_str()), (id, "phone"));
    assert_eq!(
        hub.write(move |tx| pair_client(tx, &again, "other")).await.unwrap_err().code(),
        "invalid_code"
    );
}
