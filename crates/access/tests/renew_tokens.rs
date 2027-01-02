use std::time::Duration;

use crate::support::{connect::CLIENT, hub};
use huxflux_access::renew_tokens;

#[tokio::test]
async fn an_old_refresh_token_ends_everything() {
    let hub = hub();
    let first = hub.signed_in().await;
    let second = hub.renew(&first).await.unwrap();
    assert!(hub.is_in(&first).await && hub.is_in(&second).await, "what runs isn't cut off");
    assert_eq!(hub.renew(&first).await, None);
    assert!(!hub.is_in(&first).await && !hub.is_in(&second).await);
    assert_eq!(hub.renew(&second).await, None);
}

#[tokio::test]
async fn a_refresh_token_is_only_for_its_client_and_ends_without_use() {
    let hub = hub();
    let tokens = hub.signed_in().await;
    for (client, audience) in [("other", None), (CLIENT, Some("https://hub.example"))] {
        let refresh = tokens.refresh.clone();
        assert_eq!(hub.write(move |tx| renew_tokens(tx, &refresh, client, audience)).await.unwrap(), None);
    }
    hub.store.clock.advance(Duration::from_hours(24 * 89));
    let next = hub.renew(&tokens).await.unwrap();
    hub.store.clock.advance(Duration::from_hours(24 * 90));
    assert_eq!(hub.renew(&next).await, None);
}
