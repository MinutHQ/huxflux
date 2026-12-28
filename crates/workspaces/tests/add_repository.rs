#![expect(clippy::unwrap_used, reason = "a failed test should stop here")]

mod support;

use huxflux_policy::Caller;
use huxflux_workspaces::{add_repository, repositories};
use support::{URL, an_agent, hub, repository};

#[tokio::test]
async fn the_user_adds_each_address_once() {
    let hub = hub();
    let refused = hub.write(|tx| add_repository(tx, an_agent(), "app", Some(URL))).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    let id = repository(&hub).await;
    let again = hub.write(|tx| add_repository(tx, Caller::User, "other name", Some(URL))).await;
    assert_eq!(again.unwrap_err().code(), "repository_exists");
    for _ in 0..2 {
        hub.write(|tx| add_repository(tx, Caller::User, "only a folder", None)).await.unwrap();
    }
    let saved = hub.read(repositories).await;
    assert_eq!(saved.len(), 3);
    assert_eq!(saved.first().map(|first| first.id), Some(id));
}
