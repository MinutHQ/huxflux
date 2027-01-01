use std::time::Duration;

use crate::support::{connect::CLIENT, hub};
use huxflux_access::{end_connect_requests, remove_connection, revoke_tokens};
use huxflux_policy::Caller;

#[tokio::test]
async fn signing_out_or_removing_it_ends_its_tokens_at_once() {
    let hub = hub();
    let tokens = hub.signed_in().await;
    for (client, by, is_out) in [
        ("other", tokens.access.clone(), false),
        (CLIENT, "unknown".into(), false),
        (CLIENT, tokens.access.clone(), true),
    ] {
        hub.write(move |tx| revoke_tokens(tx, &by, client)).await.unwrap();
        assert_eq!(hub.is_in(&tokens).await, !is_out, "{client}");
    }
    let tokens = hub.signed_in().await;
    let refresh = tokens.refresh.clone();
    hub.write(move |tx| revoke_tokens(tx, &refresh, CLIENT)).await.unwrap();
    assert_eq!((hub.is_in(&tokens).await, hub.renew(&tokens).await), (false, None));

    hub.store.clock.advance(Duration::from_mins(5));
    hub.write(end_connect_requests).await.unwrap();
    let tokens = hub.signed_in().await;
    let id = tokens.connection;
    hub.write(move |tx| remove_connection(tx, Caller::User, id)).await.unwrap();
    assert!(!hub.is_in(&tokens).await);
    assert_eq!(hub.renew(&tokens).await, None);
}
