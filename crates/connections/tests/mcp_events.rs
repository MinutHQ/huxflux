use std::time::Duration;

use crate::support::{World, connect, form, mcp, official::event_message, rights, stream::Stream};
use huxflux_kernel::OutsideRequestId;
use huxflux_testkit::Client;
use serde_json::{Value, json};

const FINISHED: &str = "request.finished";

async fn poll(client: &Client, name: &str, mut params: Value) -> Value {
    params["name"] = json!(name);
    let answer = mcp(client, "events/poll", params, false).await.1;
    if answer["code"].is_null() {
        event_message("PollEventsResult", &answer);
    }
    answer
}

#[tokio::test]
async fn a_client_polls_from_where_it_was() {
    let mut world = World::new().await;
    let client = world.serve().await;
    let (_, known) = mcp(&client, "events/list", json!({}), false).await;
    event_message("ListEventsResult", &known);
    assert_eq!(known["events"][0]["delivery"], json!(["poll", "push"]), "no address is approved");
    let first = poll(&client, FINISHED, json!({})).await;
    assert_eq!((&first["events"], &first["truncated"]), (&json!([]), &json!(false)));
    let (id, turn) = world.working("Go").await;
    world.asks(turn, form("Which one?")).await;
    world.refresh().await;
    world.finish(turn, "Done").await;
    world.refresh().await;
    let from = json!({ "cursor": first["cursor"] });
    let ended = poll(&client, FINISHED, from.clone()).await;
    assert_eq!(ended["events"].as_array().unwrap().len(), 1, "{ended}");
    assert_eq!(ended["events"][0]["data"], json!({ "request": id, "state": "completed" }), "and no texts");
    assert_eq!(ended["hasMore"], json!(false));
    let asked = poll(&client, "request.needs_input", from.clone()).await;
    assert_eq!(asked["events"][0]["name"], json!("request.needs_input"));
    let after = poll(&client, FINISHED, json!({ "cursor": ended["cursor"] })).await;
    assert_eq!(after["events"], json!([]));
    let only = json!({ "cursor": first["cursor"], "arguments": { "request": id } });
    assert_eq!(poll(&client, FINISHED, only).await["events"].as_array().unwrap().len(), 1);

    let wrong = poll(&client, "agent.changed", from).await;
    event_message("NotFoundError", &wrong);
    assert_eq!((&wrong["code"], &wrong["data"]["kind"]), (&json!(-32023), &json!("event")));
    for wrong in [
        json!({ "cursor": "x" }),
        json!({ "maxAgeMs": -1 }),
        json!({ "maxEvents": 0 }),
        json!({ "arguments": { "request": "x" } }),
    ] {
        assert_eq!(poll(&client, FINISHED, wrong.clone()).await["code"], json!(-32602), "{wrong}");
    }
}

#[tokio::test]
async fn others_hear_nothing() {
    let mut world = World::new().await;
    let (_, theirs) = connect(&world.hub, rights(world.machine)).await;
    let other = world.client(&theirs).await;
    let (id, turn) = world.working("Go").await;
    world.finish(turn, "Done").await;
    world.refresh().await;
    assert_eq!(poll(&other, FINISHED, json!({ "cursor": "0" })).await["events"], json!([]));
    // A request of another one can't be told from one that never was.
    let of = async |id| {
        let refusal = poll(&other, FINISHED, json!({ "arguments": { "request": id } })).await;
        event_message("ForbiddenError", &refusal);
        refusal
    };
    assert_eq!(of(id).await, of(OutsideRequestId::generate()).await);
    let params = json!({ "name": FINISHED, "arguments": { "request": id } });
    assert_eq!(mcp(&other, "events/stream", params, false).await.1["code"], json!(-32024));
}

#[tokio::test]
async fn a_stream_catches_up_goes_on_and_ends_with_the_key() {
    let mut world = World::new().await;
    world.follow_along();
    let client = world.serve().await;
    let start = json!(world.last_events().await.to_string());
    let (first, turn) = world.working("Go").await;
    world.finish(turn, "Done").await;
    world.refresh().await;
    let mut stream = Stream::events(&client, json!({ "name": FINISHED, "cursor": start })).await;
    let active = stream.expect("active").await;
    assert_eq!((&active["cursor"], &active["truncated"]), (&start, &json!(false)));
    assert_eq!(stream.expect("event").await["data"]["request"], json!(first));
    let (second, turn) = world.working("Go on").await;
    world.finish(turn, "Done").await;
    let event = stream.expect("event").await;
    assert_eq!((&event["data"]["request"], &event["cursor"]), (&json!(second), &event["eventId"]));
    world.take_back().await;
    assert_eq!(stream.expect("terminated").await["error"]["code"], json!(-32024));
    stream.expect_end().await;
}

/// A client that loses its connection right after `active` goes on from that cursor.
#[tokio::test]
async fn a_stream_that_skips_old_events_starts_before_the_new_ones() {
    let mut world = World::new().await;
    let client = world.serve().await;
    let (_, turn) = world.working("Go").await;
    world.finish(turn, "Done").await;
    world.refresh().await;
    world.hub.store.clock.advance(Duration::from_secs(60));
    let (second, turn) = world.working("Go on").await;
    world.finish(turn, "Done").await;
    world.refresh().await;
    let params = json!({ "name": FINISHED, "cursor": "0", "maxAgeMs": 1000 });
    let mut stream = Stream::events(&client, params).await;
    let active = stream.expect("active").await;
    assert_eq!(active["truncated"], json!(true));
    let again = poll(&client, FINISHED, json!({ "cursor": active["cursor"] })).await;
    assert_eq!(again["events"][0]["data"]["request"], json!(second), "{again}");
    assert_eq!(stream.expect("event").await["data"]["request"], json!(second));
}

/// News about something else must not put off the sign of life that the client waits for.
#[tokio::test]
async fn a_stream_gives_a_sign_of_life_in_time() {
    let mut world = World::new().await;
    world.follow_along();
    let client = world.serve().await;
    let params = json!({ "name": "project.completed", "heartbeatMs": 1 });
    let mut stream = Stream::events(&client, params).await;
    assert_eq!(stream.expect("active").await["heartbeatMs"], json!(1000));
    let (_, turn) = world.working("Go").await;
    let noise = async {
        loop {
            tokio::time::sleep(Duration::from_millis(300)).await;
            world.asks(turn, form("Which one?")).await;
            world.refresh().await;
        }
    };
    tokio::select! {
        said = stream.expect("heartbeat") => assert!(said["cursor"].is_string()),
        () = noise => {}
    }
}

#[tokio::test]
async fn streams_that_nobody_reads_are_limited() {
    let world = World::new().await;
    let client = world.serve().await;
    let mut open = Vec::new();
    for _ in 0..50 {
        open.push(Stream::events(&client, json!({ "name": FINISHED })).await);
    }
    let (_, refusal) = mcp(&client, "events/stream", json!({ "name": FINISHED }), false).await;
    event_message("ResourceExhaustedError", &refusal);
    assert_eq!(refusal["data"], json!({ "limit": "subscriptions", "max": 50 }));
    let (_, theirs) = connect(&world.hub, rights(world.machine)).await;
    let _others = Stream::events(&world.client(&theirs).await, json!({ "name": FINISHED })).await;
}
