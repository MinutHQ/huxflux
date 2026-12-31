use crate::support::{an_agent, everything, hub};
use huxflux_access::{KeyContent, KeyReach, add_artifact_key, artifact_key, change_artifact_key};
use huxflux_policy::Caller::User;

#[tokio::test]
async fn the_change_counts_at_once() {
    let hub = hub();
    let (id, _) = hub.write(|tx| add_artifact_key(tx, User, everything())).await.unwrap();
    let less = KeyContent { reach: KeyReach::default(), name: " Notes ".into(), ..everything() };
    let new = less.clone();
    let refused = hub.write(move |tx| change_artifact_key(tx, an_agent(), id, new)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    hub.write(move |tx| change_artifact_key(tx, User, id, less)).await.unwrap();
    let now = hub.store.read(move |connection| artifact_key(connection, id)).await.unwrap();
    assert_eq!((now.name.as_str(), now.reach), ("Notes", KeyReach::default()));
}
