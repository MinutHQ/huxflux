#![expect(clippy::unwrap_used, clippy::expect_used, reason = "a failed test should stop here")]

mod support;

use reqwest::Method;
use serde_json::json;
use support::{hub, local_client, start};

#[tokio::test]
async fn a_read_and_its_events_leave_no_gap() {
    let home = hub().await;
    home.client.pair_machine("one").await;
    let (seq, _) = home.client.get("/v1/machines").await;
    let (second, _) = home.client.pair_machine("two").await;

    let mut events = home.client.follow(&format!("?after={seq}")).await;
    let replayed = events.next().await.unwrap();
    assert_eq!((replayed.id, replayed.kind.as_str()), (Some(seq + 1), "machine.paired"));
    assert_eq!(replayed.data["topic"], format!("machine:{second}"));
    assert_eq!(replayed.data["data"]["name"], "two");

    home.client.pair_machine("three").await;
    let live = events.next().await.unwrap();
    assert_eq!((live.id, &live.data["data"]["name"]), (Some(seq + 2), &json!("three")));
}

#[tokio::test]
async fn reconnecting_continues_after_the_last_event_also_across_a_restart() {
    let home = hub().await;
    let mut events = home.client.follow("?topics=machine").await;
    home.client.pair_machine("one").await;
    let first = events.ids(1).await[0];
    home.hub.end().await;
    assert_eq!(events.next().await, None, "a hub that stops ends its streams");

    let hub = start(home.folder.path().into()).await;
    let client = local_client(&hub, &home.folder).await;
    client.pair_machine("two").await;
    client.pair_machine("three").await;
    // As a browser does it: the old address, and the newest number in a header.
    let request = client.request(Method::GET, "/v1/events?after=0&topics=machine");
    let mut response = request.header("Last-Event-ID", first.to_string()).send().await.unwrap();
    let mut text = String::new();
    while text.matches("machine.paired").count() < 4 {
        text.push_str(std::str::from_utf8(&response.chunk().await.unwrap().unwrap()).unwrap());
    }
    assert!(!text.contains(&format!("id: {first}\n")) && !text.contains("\"one\""), "{text}");
}

#[tokio::test]
async fn topics_choose_what_is_sent() {
    let home = hub().await;
    let mut all = home.client.follow("").await;
    let mut repositories = home.client.follow("?topics=repository,agent").await;
    home.client.pair_machine("one").await;
    home.client.post("/v1/repositories", &json!({ "name": "app" })).await;
    let kinds = [all.next().await.unwrap().kind, all.next().await.unwrap().kind];
    assert_eq!(kinds, ["machine.paired", "repository.added"]);
    assert_eq!(repositories.next().await.unwrap().kind, "repository.added");
}

#[tokio::test]
async fn a_client_from_another_time_must_load_again() {
    let home = hub().await;
    let mut events = home.client.follow("?after=1000000").await;
    let reset = events.next().await.unwrap();
    assert_eq!((reset.id, reset.kind.as_str()), (None, "reset"));
    assert_eq!(events.next().await, None);
}
