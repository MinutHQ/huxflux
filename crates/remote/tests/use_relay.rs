use crate::support::{RELAY, User, agent, hub};
use huxflux_remote::{relay, use_relay};

#[tokio::test]
async fn another_relay_gets_another_address() {
    let hub = hub();
    let mut addresses = Vec::new();
    for url in [RELAY, RELAY, "https://other.example/", RELAY] {
        hub.write(move |tx| use_relay(tx, User, Some(url))).await.unwrap();
        addresses.push(hub.read(relay).await.unwrap().hub());
    }
    assert_eq!(addresses[0], addresses[1], "choosing the same one again changes nothing");
    addresses.dedup();
    assert_eq!(addresses.len(), 3);
    hub.write(|tx| use_relay(tx, User, None)).await.unwrap();
    assert!(hub.read(relay).await.is_none());
}

#[tokio::test]
async fn only_the_user_opens_the_hub_to_the_outside() {
    let hub = hub();
    let refused = hub.write(|tx| use_relay(tx, agent(), Some(RELAY))).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    let wrong = hub.write(|tx| use_relay(tx, User, Some("http://relay.example"))).await;
    assert_eq!(wrong.unwrap_err().code(), "invalid_relay");
}
