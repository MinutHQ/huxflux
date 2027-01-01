//! What both systems know of each other.

use std::time::Duration;

use serde_json::json;

use crate::support::pair;

const HOUR: Duration = Duration::from_hours(1);

#[tokio::test]
async fn a_bot_that_is_no_longer_listed_loses_its_key() {
    let pair = pair().await;
    pair.other.has_bot("planner", "Planner");
    pair.agree(&["helper", "planner"]).await;
    pair.work().await;
    pair.other.lists_no_more("planner");
    pair.later(HOUR).await;
    let names: Vec<_> = pair.bots().await.into_iter().map(|(_, name)| name).collect();
    assert_eq!(names, ["Helper"]);
    assert_eq!(pair.other.link().unwrap()["agents"], json!([{ "id": "helper" }]));
}

#[tokio::test]
async fn a_bot_that_moves_to_another_server_loses_its_key() {
    let pair = pair().await;
    pair.linked().await;
    pair.other.lists("helper", "Helper", "https://elsewhere.example/bots/helper");
    pair.later(HOUR).await;
    assert_eq!(pair.bots().await, []);
}

#[tokio::test]
async fn it_goes_on_trying_to_tell_the_other_system() {
    let pair = pair().await;
    pair.agree(&["helper"]).await;
    pair.other.forget_token();
    pair.other.renewals_end_with(503);
    pair.work().await;
    assert!(pair.other.link().is_none());
    pair.other.renewals_end_with(200);
    pair.work().await;
    assert!(pair.other.link().is_none(), "it waits a moment");
    pair.later(Duration::from_secs(2)).await;
    assert!(pair.other.key("helper").is_some());
}

#[tokio::test]
async fn a_bot_that_the_user_removes_is_no_longer_named() {
    let pair = pair().await;
    let (_, bot) = pair.linked().await;
    let remove =
        pair.hub.write(move |tx| huxflux_access::remove_connection(tx, huxflux_policy::Caller::User, bot));
    remove.await.unwrap();
    pair.work().await;
    assert_eq!(pair.other.link().unwrap()["agents"], json!([]));
}
