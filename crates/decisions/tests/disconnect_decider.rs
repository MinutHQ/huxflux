use huxflux_decisions::{ask, disconnect_decider};
use huxflux_policy::Caller::User;

use crate::support::{KEY, hub, played, question};

#[tokio::test]
async fn afterwards_nothing_is_asked_and_the_key_is_gone() {
    let hub = hub();
    hub.connect(User, played(Some(KEY))).await.unwrap();
    hub.store.write(|tx| disconnect_decider(tx, User)).await.unwrap();
    assert_eq!(hub.connection().await, None);
    assert_eq!(ask(&hub.store, &hub.deciders, question()).await.unwrap(), None);
    assert!(hub.played.heard.lock().unwrap().is_empty());
    assert_eq!(hub.connect(User, played(None)).await, Err("key_missing"));
}
