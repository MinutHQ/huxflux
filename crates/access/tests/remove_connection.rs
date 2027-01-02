use crate::support::{hub, some_rights};
use huxflux_access::{
    add_connection, authenticate_connection, change_connection, connection_name, connections,
    remove_connection, rights,
};
use huxflux_policy::Caller;

#[tokio::test]
async fn its_key_and_rights_end_but_its_name_stays() {
    let hub = hub();
    let (id, key) =
        hub.write(|tx| add_connection(tx, Caller::User, "planner", None, some_rights())).await.unwrap();
    let refused = hub.write(move |tx| remove_connection(tx, Caller::Outside(id), id)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    hub.write(move |tx| remove_connection(tx, Caller::User, id)).await.unwrap();
    let read = hub.store.read(move |connection| {
        assert_eq!(authenticate_connection(connection, &key).unwrap_err().code(), "unknown_connection");
        assert_eq!(rights(connection, id).unwrap_err().code(), "connection_removed");
        assert_eq!(connections(connection)?, []);
        connection_name(connection, id)
    });
    assert_eq!(read.await.unwrap(), "planner");
    let again = hub.write(move |tx| remove_connection(tx, Caller::User, id)).await;
    assert_eq!(again.unwrap_err().code(), "connection_not_found");
    let back = hub.write(move |tx| change_connection(tx, Caller::User, id, "x", None, some_rights())).await;
    assert_eq!(back.unwrap_err().code(), "connection_not_found", "it can't come back like this");
}
