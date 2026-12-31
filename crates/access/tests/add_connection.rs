use crate::support::{an_agent, hub, some_rights};
use huxflux_access::{
    Rights, add_client, add_connection, authenticate_client, authenticate_connection, connections, rights,
};
use huxflux_policy::Caller;

#[tokio::test]
async fn only_the_user_adds_one_and_its_key_is_no_key_of_an_app() {
    let hub = hub();
    let refused = hub.write(|tx| add_connection(tx, an_agent(), "other", some_rights())).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    let wanted = some_rights();
    let given = wanted.clone();
    let (id, key) = hub.write(move |tx| add_connection(tx, Caller::User, " planner ", given)).await.unwrap();
    let another = hub.write(move |tx| add_connection(tx, Caller::Outside(id), "more", some_rights())).await;
    assert_eq!(another.unwrap_err().code(), "user_only", "it can't give itself another key");
    let (_, app) = hub.write(|tx| add_client(tx, Caller::User, "app")).await.unwrap();

    let read = hub.store.read(move |connection| {
        assert_eq!(authenticate_client(connection, &key).unwrap_err().code(), "unknown_client");
        assert_eq!(authenticate_connection(connection, &app).unwrap_err().code(), "unknown_connection");
        assert_eq!(rights(connection, id)?, wanted);
        assert_eq!(connections(connection)?.len(), 1);
        authenticate_connection(connection, &key)
    });
    assert_eq!(read.await.unwrap().name, "planner");
}

#[tokio::test]
async fn the_key_itself_is_never_saved() {
    let hub = hub();
    let (id, key) = hub.write(|tx| add_connection(tx, Caller::User, "planner", some_rights())).await.unwrap();
    let saved = hub.store.read(move |connection| {
        let sql = "SELECT group_concat(token_hash) || (SELECT group_concat(data) FROM events)
                   FROM access_connections WHERE id = ?1";
        Ok(connection.query_row(sql, [id.to_string()], |row| row.get::<_, String>(0))?)
    });
    assert!(!saved.await.unwrap().contains(&key));
}

#[tokio::test]
async fn an_address_to_call_back_must_be_protected() {
    let open = Rights { callbacks: ["http://a.dev".parse().unwrap()].into(), ..some_rights() };
    let refused = hub().write(|tx| add_connection(tx, Caller::User, "planner", open)).await;
    assert_eq!(refused.unwrap_err().code(), "invalid_callback");
}
