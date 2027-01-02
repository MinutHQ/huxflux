use crate::support::{RELAY, User, hub, key};
use huxflux_access::remove_client;
use huxflux_remote::{client_of, create_link, pair_app, use_relay};

#[tokio::test]
async fn an_app_is_known_by_its_key_until_it_is_removed() {
    let (hub, own, app) = (hub(), key(), key());
    hub.write(|tx| use_relay(tx, User, Some(RELAY))).await.unwrap();
    let (link, _) = hub.write(move |tx| create_link(tx, User, own)).await.unwrap();
    let code = link.code.clone();
    let (client, _) = hub.write(move |tx| pair_app(tx, &code, "phone", app)).await.unwrap();
    assert_eq!(hub.read(move |connection| client_of(connection, app)).await, Some(client));

    let again = hub.write(move |tx| pair_app(tx, &link.code, "thief", key())).await;
    assert_eq!(again.unwrap_err().code(), "invalid_code");
    hub.write(move |tx| remove_client(tx, User, client)).await.unwrap();
    assert_eq!(hub.read(move |connection| client_of(connection, app)).await, None);

    let (link, _) = hub.write(move |tx| create_link(tx, User, own)).await.unwrap();
    let paired = hub.write(move |tx| pair_app(tx, &link.code, "phone", app)).await.unwrap();
    assert_eq!(hub.read(move |connection| client_of(connection, app)).await, Some(paired.0));
}
