use crate::support::{an_agent, hub, some_rights};
use huxflux_access::{Rights, add_connection, authenticate_connection, change_connection, rights};
use huxflux_kernel::ConnectionId;
use huxflux_policy::Caller;

#[tokio::test]
async fn new_rights_count_at_once_and_the_key_stays() {
    let hub = hub();
    let (id, key) = hub.write(|tx| add_connection(tx, Caller::User, "planner", some_rights())).await.unwrap();
    for caller in [an_agent(), Caller::Outside(id)] {
        let more = Rights { workers: 100, ..some_rights() };
        let refused = hub.write(move |tx| change_connection(tx, caller, id, "x", more)).await;
        assert_eq!(refused.unwrap_err().code(), "user_only");
    }
    let less = Rights { workers: 1, ..some_rights() };
    hub.write(move |tx| change_connection(tx, Caller::User, id, "other", less)).await.unwrap();
    let read = hub.store.read(move |connection| {
        Ok((rights(connection, id)?.workers, authenticate_connection(connection, &key)?.name))
    });
    assert_eq!(read.await.unwrap(), (1, "other".into()));
    let unknown = ConnectionId::generate();
    let refused = hub.write(move |tx| change_connection(tx, Caller::User, unknown, "x", some_rights())).await;
    assert_eq!(refused.unwrap_err().code(), "connection_not_found");
}
