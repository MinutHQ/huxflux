use std::{collections::BTreeSet, time::Duration};

use crate::support::{
    Receiver, World, connect,
    hooks::{ASKED, FINISHED, header, is_signed, number, secret, subscribe, try_to_subscribe, wanted},
    mcp,
    official::event_message,
    rights,
};
use huxflux_access::Rights;
use huxflux_kernel::OutsideRequestId;
use serde_json::json;

const MINUTE: Duration = Duration::from_mins(1);

#[tokio::test]
async fn asking_again_renews_a_subscription() {
    let mut world = World::new().await;
    let mut receiver = Receiver::secure(&mut world).await;
    let client = world.serve().await;
    let (_, known) = mcp(&client, "events/list", json!({}), false).await;
    assert_eq!(known["events"][0]["delivery"], json!(["poll", "push", "webhook"]));
    let mut asked = wanted(FINISHED, &receiver.address("a"));
    let first = subscribe(&client, asked.clone()).await;
    assert_eq!((&first["truncated"], &first["deliveryStatus"]), (&json!(false), &json!(null)));
    world.finished().await;
    world.call().await;
    world.hub.store.clock.advance(50 * MINUTE);
    asked["cursor"] = first["cursor"].clone();
    asked["delivery"]["secret"] = json!(secret(2));
    let second = subscribe(&client, asked.clone()).await;
    assert_eq!((&second["id"], world.hooks().await), (&first["id"], (1, 0)), "nothing is sent twice");
    assert_ne!(second["refreshBefore"], first["refreshBefore"]);
    assert!(number(&second["cursor"]) > number(&first["cursor"]));
    let status = &second["deliveryStatus"];
    assert_eq!((&status["active"], &status["lastError"]), (&json!(true), &json!(null)));
    assert!(status["lastDeliveryAt"].is_string());

    receiver.calls();
    world.finished().await;
    world.call().await;
    let call = receiver.calls().remove(0);
    assert!(is_signed(&call, 1) && is_signed(&call, 2), "for a while, both secrets count");
    world.hub.store.clock.advance(20 * MINUTE);
    subscribe(&client, asked).await;
    world.hub.store.clock.advance(41 * MINUTE);
    world.finished().await;
    world.call().await;
    let call = receiver.calls().remove(0);
    assert!(!is_signed(&call, 1) && is_signed(&call, 2));
}

#[tokio::test]
async fn it_ends_by_itself_and_goes_on_from_where_the_client_was() {
    let mut world = World::new().await;
    let mut receiver = Receiver::secure(&mut world).await;
    let client = world.serve().await;
    let mut asked = wanted(FINISHED, &receiver.address("a"));
    asked["ttlMs"] = json!(1);
    let first = subscribe(&client, asked.clone()).await;
    world.hub.store.clock.advance(4 * MINUTE);
    world.finished().await;
    world.call().await;
    assert_eq!(receiver.calls().len(), 1, "five minutes at least");
    world.hub.store.clock.advance(2 * MINUTE);
    let missed = world.finished().await;
    world.call().await;
    assert_eq!((receiver.calls().len(), world.hooks().await), (0, (0, 0)), "with its secrets");

    asked["cursor"] = first["cursor"].clone();
    asked["maxAgeMs"] = json!(60_000);
    let again = subscribe(&client, asked).await;
    assert_eq!((&again["id"], &again["truncated"]), (&first["id"], &json!(true)));
    world.call().await;
    let calls = receiver.calls();
    assert_eq!(calls.len(), 1, "the other one is too old");
    assert_eq!(calls[0].body["data"]["request"], missed);
    assert!(number(&again["cursor"]) < number(&calls[0].body["eventId"]), "before what is still sent");
}

#[tokio::test]
async fn it_hears_only_about_the_request_and_the_event_that_it_asked_for() {
    let mut world = World::new().await;
    let mut receiver = Receiver::secure(&mut world).await;
    let client = world.serve().await;
    let (one, turn) = world.working("Go").await;
    let mut only = wanted(FINISHED, &receiver.address("one"));
    only["arguments"] = json!({ "request": one });
    let only = subscribe(&client, only).await;
    subscribe(&client, wanted(FINISHED, &receiver.address("all"))).await;
    subscribe(&client, wanted(ASKED, &receiver.address("asked"))).await;
    world.finished().await;
    world.finish(turn, "Done").await;
    world.refresh().await;
    world.call().await;
    let mut calls = receiver.calls();
    calls.sort_by(|a, b| a.path.cmp(&b.path));
    let paths: Vec<_> = calls.iter().map(|call| call.path.as_str()).collect();
    assert_eq!(paths, ["/hooks/all", "/hooks/all", "/hooks/one"]);
    assert_eq!(calls[2].body["data"]["request"], json!(one));
    assert_eq!(json!(header(&calls[2], "x-mcp-subscription-id")), only["id"]);
}

#[tokio::test]
async fn what_the_standard_or_the_user_does_not_allow_is_refused() {
    let world = World::new().await;
    let approved = ["https://a.dev/hooks", "https://10.0.0.1/hooks"].map(|url| url.parse().unwrap());
    world.allow(Rights { callbacks: BTreeSet::from(approved), ..rights(world.machine) }).await;
    let client = world.serve().await;
    let good = || wanted(FINISHED, "https://a.dev/hooks/x");
    let with = |pointer: &str, value| {
        let mut asked = good();
        *asked.pointer_mut(pointer).unwrap() = value;
        asked
    };
    let mut of_another = good();
    of_another["arguments"] = json!({ "request": OutsideRequestId::generate() });
    let mut endless = good();
    endless["ttlMs"] = json!(0);
    let mut nowhere = good();
    nowhere["delivery"].as_object_mut().unwrap().remove("mode");
    for (asked, code, name) in [
        (with("/delivery/url", json!("http://localhost:1/hooks")), -32602, None),
        (with("/delivery/secret", json!("whsec_c2hvcnQ=")), -32602, None),
        (endless, -32602, None),
        (nowhere, -32602, None),
        (with("/delivery/mode", json!("mail")), -32026, Some("UnsupportedError")),
        (with("/name", json!("agent.changed")), -32023, Some("NotFoundError")),
        (with("/delivery/url", json!("https://a.dev/other")), -32024, Some("ForbiddenError")),
        (with("/delivery/url", json!("https://b.dev/hooks")), -32024, Some("ForbiddenError")),
        (with("/delivery/url", json!("https://10.0.0.1/hooks")), -32024, Some("ForbiddenError")),
        (of_another, -32024, Some("ForbiddenError")),
    ] {
        let refusal = try_to_subscribe(&client, asked.clone()).await;
        assert_eq!(refusal["code"], json!(code), "{asked} {refusal}");
        if let Some(name) = name {
            event_message(name, &refusal);
        }
    }
    assert_eq!(world.hooks().await, (0, 0));
}

#[tokio::test]
async fn a_connection_has_a_limit_of_its_own() {
    let world = World::new().await;
    let approved = BTreeSet::from(["https://a.dev".parse().unwrap()]);
    let rights = Rights { callbacks: approved, ..rights(world.machine) };
    world.allow(rights.clone()).await;
    let client = world.serve().await;
    let address = |number| wanted(FINISHED, &format!("https://a.dev/{number}"));
    for number in 0..50 {
        subscribe(&client, address(number)).await;
    }
    let refusal = try_to_subscribe(&client, address(50)).await;
    event_message("ResourceExhaustedError", &refusal);
    assert_eq!(refusal["data"], json!({ "limit": "subscriptions", "max": 50 }));
    subscribe(&client, address(0)).await;
    let (_, theirs) = connect(&world.hub, rights).await;
    subscribe(&world.client(&theirs).await, address(0)).await;
    assert_eq!(world.hooks().await.0, 51);
}

#[tokio::test]
async fn addresses_and_secrets_are_not_readable_in_the_database() {
    let mut world = World::new().await;
    let receiver = Receiver::secure(&mut world).await;
    let url = receiver.address("a?code=hidden");
    subscribe(&world.serve().await, wanted(FINISHED, &url)).await;
    let read =
        |row: &rusqlite::Row<'_>| Ok(format!("{} {}", row.get::<_, String>(0)?, row.get::<_, String>(1)?));
    let sql = "SELECT url, secrets FROM connections_webhooks";
    let saved = world.hub.read(move |connection| Ok(connection.query_row(sql, [], read)?)).await;
    assert!(!saved.contains("https") && !saved.contains(&secret(1)), "{saved}");
}
