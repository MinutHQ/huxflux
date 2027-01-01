use crate::support::{an_agent, everything, hub, some_rights};
use huxflux_access::{
    KeyContent, KeyReach, add_artifact_key, add_client, add_connection, artifact_keys, authenticate_client,
    authenticate_connection, is_artifact_key, use_artifact_key,
};
use huxflux_commonartifacts::Right;
use huxflux_kernel::ErrorKind::Unauthenticated;
use huxflux_policy::Caller::User;

#[tokio::test]
async fn no_kind_of_key_works_as_another() {
    let hub = hub();
    let (id, key) = hub.write(|tx| add_artifact_key(tx, User, everything())).await.unwrap();
    let (_, app) = hub.write(|tx| add_client(tx, User, "app")).await.unwrap();
    let (_, outside) =
        hub.write(|tx| add_connection(tx, User, "planner", None, some_rights())).await.unwrap();
    assert!(is_artifact_key(&key) && !is_artifact_key(&app) && !is_artifact_key(&outside));
    assert_eq!(use_artifact_key(&hub.store, &key).await.unwrap().id, id);
    for other in [&app, &outside, "", "huxflux_artifacts_"] {
        assert_eq!(use_artifact_key(&hub.store, other).await.unwrap_err().kind(), Unauthenticated);
    }
    let read = hub.store.read(move |connection| {
        assert_eq!(authenticate_client(connection, &key).unwrap_err().code(), "unknown_client");
        assert_eq!(authenticate_connection(connection, &key).unwrap_err().code(), "unknown_connection");
        Ok(())
    });
    read.await.unwrap();
}

#[tokio::test]
async fn only_the_user_makes_one_and_it_is_never_saved() {
    let hub = hub();
    let refused = hub.write(|tx| add_artifact_key(tx, an_agent(), everything())).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    let blind = KeyContent { can: [Right::Write].into_iter().collect(), ..everything() };
    let refused = hub.write(|tx| add_artifact_key(tx, User, blind)).await;
    assert_eq!(refused.unwrap_err().code(), "read_needed");
    let (_, key) = hub.write(|tx| add_artifact_key(tx, User, everything())).await.unwrap();
    let saved = hub.store.read(|connection| {
        let sql = "SELECT group_concat(token_hash) || (SELECT group_concat(data) FROM events)
                   FROM access_artifact_keys";
        Ok(connection.query_row(sql, [], |row| row.get::<_, String>(0))?)
    });
    assert!(!saved.await.unwrap().contains(&key));
}

#[tokio::test]
async fn it_shows_when_it_was_used() {
    let hub = hub();
    let (_, key) = hub.write(|tx| add_artifact_key(tx, User, everything())).await.unwrap();
    let shown = async || hub.store.read(artifact_keys).await.unwrap().remove(0);
    let new = shown().await;
    assert_eq!((new.name.as_str(), new.reach, new.last_used_at_ms), ("Planner", KeyReach::Everything, None));
    use_artifact_key(&hub.store, &key).await.unwrap();
    assert!(shown().await.last_used_at_ms.is_some_and(|used| used >= new.created_at_ms));
}
