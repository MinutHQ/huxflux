use std::pin::pin;

use crate::support::{an_agent, everything, hub};
use huxflux_access::{
    add_artifact_key, artifact_key, change_artifact_key, remove_artifact_key, until_key_removed,
    use_artifact_key,
};
use huxflux_kernel::ErrorKind::Unauthenticated;
use huxflux_policy::Caller::User;

#[tokio::test]
async fn it_ends_at_once_also_for_what_is_open() {
    let hub = hub();
    let (id, key) = hub.write(|tx| add_artifact_key(tx, User, everything())).await.unwrap();
    let (other, _) = hub.write(|tx| add_artifact_key(tx, User, everything())).await.unwrap();
    let refused = hub.write(move |tx| remove_artifact_key(tx, an_agent(), id)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");

    let mut ended = pin!(until_key_removed(&hub.store, id));
    let another = hub.write(move |tx| remove_artifact_key(tx, User, other));
    tokio::select! {
        biased;
        () = &mut ended => unreachable!("this one is still there"),
        done = another => done.unwrap(),
    }
    hub.write(move |tx| remove_artifact_key(tx, User, id)).await.unwrap();
    ended.await;
    until_key_removed(&hub.store, id).await;

    assert_eq!(use_artifact_key(&hub.store, &key).await.unwrap_err().kind(), Unauthenticated);
    let read = hub.store.read(move |connection| artifact_key(connection, id)).await;
    assert_eq!(read.unwrap_err().kind(), Unauthenticated, "also in the middle of a request");
    let back = hub.write(move |tx| change_artifact_key(tx, User, id, everything())).await;
    assert_eq!(back.unwrap_err().code(), "artifact_key_not_found");
}
