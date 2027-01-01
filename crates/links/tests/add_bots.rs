use reqwest::Method;
use serde_json::{Value, json};

use crate::support::{Pair, choice, pair};

async fn offered(pair: &Pair, path: &str) -> Value {
    let request = pair.app.request(Method::GET, path);
    request.send().await.unwrap().error_for_status().unwrap().json().await.unwrap()
}

#[tokio::test]
async fn the_user_chooses_each_new_one() {
    let pair = pair().await;
    let (link, _) = pair.linked().await;
    let path = format!("/v1/links/{link}/bots");
    assert_eq!(offered(&pair, &path).await, json!([]));
    pair.other.has_bot("planner", "Planner");
    let offers = offered(&pair, &path).await;
    assert_eq!((offers.as_array().unwrap().len(), &offers[0]["code"]), (1, &json!("planner")));
    assert_eq!(pair.bots().await.len(), 1, "an offer isn't enough");

    let other = json!({ "bots": [choice("other")] });
    assert_eq!(pair.app.refused(Method::POST, &path, &other).await.1, "bot_not_found");
    pair.app.post(&path, &json!({ "bots": [choice("planner")] })).await;
    pair.work().await;
    let helper = pair.other.key("helper");
    assert!(helper.is_some() && pair.other.key("planner").is_some());
    assert_eq!(pair.bots().await.len(), 2);
}
