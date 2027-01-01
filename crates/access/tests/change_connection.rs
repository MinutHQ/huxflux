use crate::support::{an_agent, hub, some_rights};
use huxflux_access::{
    Rights, add_connection, authenticate_connection, bot_author, change_connection, rights,
};
use huxflux_kernel::{ConnectionId, FileHash};
use huxflux_policy::Caller;

#[tokio::test]
async fn new_rights_count_at_once_and_the_key_stays() {
    let hub = hub();
    let (id, key) =
        hub.write(|tx| add_connection(tx, Caller::User, "planner", None, some_rights())).await.unwrap();
    for caller in [an_agent(), Caller::Outside(id)] {
        let more = Rights { workers: 100, ..some_rights() };
        let refused = hub.write(move |tx| change_connection(tx, caller, id, "x", None, more)).await;
        assert_eq!(refused.unwrap_err().code(), "user_only");
    }
    let less = Rights { workers: 1, ..some_rights() };
    hub.write(move |tx| change_connection(tx, Caller::User, id, "other", None, less)).await.unwrap();
    let read = hub.store.read(move |connection| {
        Ok((rights(connection, id)?.workers, authenticate_connection(connection, &key)?.name))
    });
    assert_eq!(read.await.unwrap(), (1, "other".into()));
    let picture = FileHash::of(b"picture");
    hub.write(move |tx| change_connection(tx, Caller::User, id, "Helper]", Some(picture), some_rights()))
        .await
        .unwrap();
    let author = hub.store.read(move |connection| bot_author(connection, id)).await.unwrap();
    assert_eq!((author.name.as_str(), author.picture), ("Helper", Some(picture)), "for its next message");
    let unknown = ConnectionId::generate();
    let refused =
        hub.write(move |tx| change_connection(tx, Caller::User, unknown, "x", None, some_rights())).await;
    assert_eq!(refused.unwrap_err().code(), "connection_not_found");
}
