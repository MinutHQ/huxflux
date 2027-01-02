use crate::support::{User, agent, hub, key};
use huxflux_access::add_client;
use huxflux_remote::{add_key, client_of};

#[tokio::test]
async fn an_app_has_one_key_and_can_not_take_that_of_another() {
    let (hub, old, new) = (hub(), key(), key());
    let one = hub.write(|tx| add_client(tx, User, "one")).await.unwrap().0;
    let other = hub.write(|tx| add_client(tx, User, "other")).await.unwrap().0;
    for key in [old, new, new] {
        hub.write(move |tx| add_key(tx, User, one, key)).await.unwrap();
    }
    assert_eq!(hub.read(move |connection| client_of(connection, old)).await, None);
    assert_eq!(hub.read(move |connection| client_of(connection, new)).await, Some(one));
    let taken = hub.write(move |tx| add_key(tx, User, other, new)).await;
    assert_eq!(taken.unwrap_err().code(), "key_in_use");
    let refused = hub.write(move |tx| add_key(tx, agent(), one, old)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
}
