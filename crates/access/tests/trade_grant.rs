use std::time::Duration;

use crate::support::hub;
use huxflux_access::Trade;

#[tokio::test]
async fn a_grant_is_only_for_who_asked_for_it() {
    let hub = hub();
    let grant = hub.granted().await;
    let wrong: [fn(&mut Trade<'_>); 5] = [
        |trade| trade.grant = "other",
        |trade| trade.client = "https://other.example/client.json",
        |trade| trade.redirect = Some("https://other.example/back"),
        |trade| trade.verifier = "another-secret-0123456789-0123456789-0123456789",
        |trade| trade.audience = Some("https://hub.example/a2a"),
    ];
    for change in wrong {
        assert_eq!(hub.trade(&grant, change).await, None);
    }
    let tokens = hub.trade(&grant, |_| {}).await.unwrap();
    assert!(hub.is_in(&tokens).await);
    assert_eq!(hub.trade(&grant, |_| {}).await, None);
    assert!(!hub.is_in(&tokens).await, "someone has copied the grant");
}

#[tokio::test]
async fn a_grant_ends_after_a_minute() {
    let hub = hub();
    let grant = hub.granted().await;
    hub.store.clock.advance(Duration::from_mins(1));
    assert_eq!(hub.trade(&grant, |_| {}).await, None);
}

#[tokio::test]
async fn a_token_opens_one_address_for_an_hour() {
    let hub = hub();
    let tokens = hub.signed_in().await;
    assert_eq!(hub.comes(&tokens.access, "hub.example", "/mcp").await.unwrap(), tokens.connection);
    for (host, path) in [("hub.example", "/a2a/tasks"), ("other.example", "/mcp")] {
        let refused = hub.comes(&tokens.access, host, path).await.unwrap_err();
        assert_eq!(refused.code(), "unknown_connection", "{host}{path}");
    }
    assert!(hub.comes(&tokens.refresh, "hub.example", "/mcp").await.is_err(), "only for a new pair");
    hub.store.clock.advance(Duration::from_hours(1));
    assert!(!hub.is_in(&tokens).await);
    let next = hub.renew(&tokens).await.unwrap();
    assert!(hub.is_in(&next).await);
    assert_eq!(next.connection, tokens.connection);
}

#[tokio::test]
async fn no_token_is_saved() {
    let hub = hub();
    hub.signed_in().await;
    let saved = hub.store.read(|connection| {
        let sql = "SELECT (SELECT group_concat(data) FROM events)
            || (SELECT group_concat(hash) FROM access_tokens)
            || (SELECT group_concat(family_hash || refresh_hash) FROM access_sign_ins)
            || (SELECT group_concat(page_hash || grant_hash) FROM access_connect_requests)";
        Ok(connection.query_row(sql, [], |row| row.get::<_, String>(0))?)
    });
    let saved = saved.await.unwrap();
    assert!(!saved.contains("huxflux_"), "{saved}");
}
