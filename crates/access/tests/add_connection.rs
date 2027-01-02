use crate::support::{an_agent, hub, some_rights};
use huxflux_access::{
    Rights, add_client, add_connection, authenticate_client, authenticate_connection, bot_author,
    connections, rights,
};
use huxflux_policy::Caller;

#[tokio::test]
async fn only_the_user_adds_one_and_its_key_is_no_key_of_an_app() {
    let hub = hub();
    let refused = hub.write(|tx| add_connection(tx, an_agent(), "other", None, some_rights())).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    let wanted = some_rights();
    let given = wanted.clone();
    let (id, key) =
        hub.write(move |tx| add_connection(tx, Caller::User, " planner ", None, given)).await.unwrap();
    let another =
        hub.write(move |tx| add_connection(tx, Caller::Outside(id), "more", None, some_rights())).await;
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
    let (id, key) =
        hub.write(|tx| add_connection(tx, Caller::User, "planner", None, some_rights())).await.unwrap();
    let saved = hub.store.read(move |connection| {
        let sql = "SELECT group_concat(token_hash) || (SELECT group_concat(data) FROM events)
                   FROM access_connections WHERE id = ?1";
        Ok(connection.query_row(sql, [id.to_string()], |row| row.get::<_, String>(0))?)
    });
    assert!(!saved.await.unwrap().contains(&key));
}

#[tokio::test]
async fn it_can_not_look_like_the_user() {
    let hub = hub();
    let add = hub.write(|tx| add_connection(tx, Caller::User, "you", None, some_rights()));
    let (id, _) = add.await.unwrap();
    let author = hub.store.read(move |connection| bot_author(connection, id)).await.unwrap();
    assert_eq!(author.name, "you (bot)");
}

#[tokio::test]
async fn an_address_to_call_back_must_be_protected() {
    let open = Rights { callbacks: ["http://a.dev".parse().unwrap()].into(), ..some_rights() };
    let refused = hub().write(|tx| add_connection(tx, Caller::User, "planner", None, open)).await;
    assert_eq!(refused.unwrap_err().code(), "invalid_callback");
}
