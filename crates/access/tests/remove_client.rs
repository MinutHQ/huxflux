use crate::support::{an_agent, hub};
use huxflux_access::{add_client, authenticate_client, remove_client, until_removed};
use huxflux_policy::Caller;
use std::pin::pin;
use tokio::{join, select};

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

/// For answers that stay open. Otherwise a device would see everything until it lets go itself.
#[tokio::test]
async fn whoever_follows_something_for_it_learns_it() {
    let hub = hub();
    let (id, _) = hub.write(|tx| add_client(tx, Caller::User, "app")).await.unwrap();
    let (other, _) = hub.write(|tx| add_client(tx, Caller::User, "phone")).await.unwrap();
    let mut removed = pin!(until_removed(&hub.store, id.to_string()));
    let other_removed = hub.write(move |tx| remove_client(tx, Caller::User, other));
    select! {
        () = &mut removed => panic!("it is still there"),
        result = other_removed => result.unwrap(),
    }
    let ((), result) = join!(removed, hub.write(move |tx| remove_client(tx, Caller::User, id)));
    result.unwrap();
    until_removed(&hub.store, id.to_string()).await;
}
