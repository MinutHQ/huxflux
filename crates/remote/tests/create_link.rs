use crate::support::{RELAY, User, agent, hub, key};
use huxflux_remote::{create_link, relay, use_relay};

#[tokio::test]
async fn a_link_says_where_the_hub_is_and_how_to_recognise_it() {
    let (hub, own) = (hub(), key());
    let none = hub.write(move |tx| create_link(tx, User, own)).await;
    assert_eq!(none.unwrap_err().code(), "no_relay");
    hub.write(|tx| use_relay(tx, User, Some(RELAY))).await.unwrap();
    let (link, _) = hub.write(move |tx| create_link(tx, User, own)).await.unwrap();
    assert_eq!((link.relay.as_str(), link.key), (RELAY, own));
    assert_eq!(link.hub, hub.read(relay).await.unwrap().hub());
    let refused = hub.write(move |tx| create_link(tx, agent(), own)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
}
