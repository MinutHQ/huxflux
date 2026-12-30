#![expect(clippy::unwrap_used, reason = "a failed test should stop here")]

mod support;

use huxflux_access::{add_client, authenticate_client, remove_client};
use huxflux_policy::Caller;
use support::{an_agent, hub};

#[tokio::test]
async fn its_token_stops_working() {
    let hub = hub();
    let (id, token) = hub.write(|tx| add_client(tx, Caller::User, "app")).await.unwrap();
    let refused = hub.write(move |tx| remove_client(tx, an_agent(), id)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");

    hub.write(move |tx| remove_client(tx, Caller::User, id)).await.unwrap();
    let refused = hub.store.read(move |connection| authenticate_client(connection, &token)).await;
    assert_eq!(refused.unwrap_err().code(), "unknown_client");
    let again = hub.write(move |tx| remove_client(tx, Caller::User, id)).await;
    assert_eq!(again.unwrap_err().code(), "client_not_found");
}
