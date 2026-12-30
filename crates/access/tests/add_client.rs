#![expect(clippy::unwrap_used, reason = "a failed test should stop here")]

mod support;

use huxflux_access::{add_client, authenticate_client, clients};
use huxflux_policy::Caller;
use support::{an_agent, hub};

#[tokio::test]
async fn only_the_user_can_and_the_token_works() {
    let hub = hub();
    let refused = hub.write(|tx| add_client(tx, an_agent(), "app")).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    let (id, token) = hub.write(|tx| add_client(tx, Caller::User, " app ")).await.unwrap();

    let client = hub.store.read(move |connection| authenticate_client(connection, &token)).await.unwrap();
    assert_eq!((client.id, client.name.as_str()), (id, "app"));
    assert_eq!(hub.store.read(clients).await.unwrap(), [client]);
    for wrong in ["", "huxflux_client_00"] {
        let refused = hub.store.read(move |connection| authenticate_client(connection, wrong)).await;
        assert_eq!(refused.unwrap_err().code(), "unknown_client");
    }
}
