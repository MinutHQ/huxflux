use std::time::Duration;

use huxflux_access::{authenticate_connection, links};
use huxflux_links::end_link;
use huxflux_policy::Caller;
use reqwest::Method;
use serde_json::json;
use tokio::time::{sleep, timeout};

use crate::support::{Pair, pair};

async fn has_ended(pair: &Pair, key: &str) {
    let key = key.to_owned();
    assert!(pair.hub.read(links).await.is_empty() && pair.bots().await.is_empty());
    let known = pair.hub.store.read(move |connection| authenticate_connection(connection, &key)).await;
    assert_eq!(known.unwrap_err().code(), "unknown_connection");
    let kept = pair.hub.read(|connection| {
        let sql = "SELECT (SELECT count(*) FROM links_systems) + (SELECT count(*) FROM links_bots)";
        Ok(connection.query_row(sql, [], |row| row.get::<_, i64>(0))?)
    });
    assert_eq!(kept.await, 0);
}

#[tokio::test]
async fn the_user_ends_both_directions_at_once() {
    let pair = pair().await;
    let (link, _) = pair.linked().await;
    let key = pair.other.key("helper").unwrap();
    let (status, _) = pair.app.send(Method::DELETE, &format!("/v1/links/{link}"), &json!({})).await;
    assert_eq!(status, 204);
    has_ended(&pair, &key).await;
    let told = async {
        while pair.other.link().is_some() {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(Duration::from_secs(10), told).await.expect("the other system is told");
    // Linking again is a new sign-in with new keys.
    pair.linked().await;
    assert_ne!(pair.other.key("helper").unwrap(), key);
}

#[tokio::test]
async fn it_ends_here_even_if_the_other_system_is_gone() {
    let pair = pair().await;
    let (link, _) = pair.linked().await;
    let key = pair.other.key("helper").unwrap();
    pair.other.forget_token();
    pair.other.renewals_end_with(503);
    pair.later(Duration::from_hours(2)).await;
    let (status, _) = pair.app.send(Method::DELETE, &format!("/v1/links/{link}"), &json!({})).await;
    assert_eq!(status, 204);
    has_ended(&pair, &key).await;
}

#[tokio::test]
async fn a_sign_in_that_was_taken_back_ends_both_directions() {
    let pair = pair().await;
    pair.linked().await;
    let key = pair.other.key("helper").unwrap();
    pair.other.renewals_end_with(400);
    pair.later(Duration::from_hours(2)).await;
    has_ended(&pair, &key).await;
}

#[tokio::test]
async fn a_break_or_a_problem_over_there_ends_nothing() {
    let pair = pair().await;
    pair.linked().await;
    for status in [429, 503] {
        pair.other.renewals_end_with(status);
        pair.later(Duration::from_hours(2)).await;
        assert_eq!(pair.hub.read(links).await.len(), 1, "{status}");
    }
    pair.other.renewals_end_with(200);
    pair.later(Duration::from_hours(1)).await;
    assert_eq!(pair.other.renewals(), 1);
}

#[tokio::test]
async fn only_the_user_or_the_other_system_can_end_it() {
    let pair = pair().await;
    let (link, bot) = pair.linked().await;
    let refused = pair.hub.write(move |tx| end_link(tx, Some(Caller::Outside(bot)), link)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    pair.hub.write(move |tx| end_link(tx, None, link)).await.unwrap();
    assert_eq!(pair.hub.read(links).await, []);
}
