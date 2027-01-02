use std::{collections::BTreeSet, time::Duration};

use crate::support::{
    Receiver, World, connect, form,
    hooks::{ASKED, FINISHED, header, is_signed, number, subscribe, wanted},
    official::event_message,
    rights,
};
use huxflux_access::Rights;
use huxflux_kernel::Service;
use serde_json::json;
use tokio_util::sync::CancellationToken;

const SECONDS: Duration = Duration::from_secs(1);
const HOURS: Duration = Duration::from_secs(3600);

#[tokio::test]
async fn an_event_is_sent_once_with_a_signature_and_without_texts() {
    let mut world = World::new().await;
    let mut receiver = Receiver::secure(&mut world).await;
    let client = world.serve().await;
    let hook = subscribe(&client, wanted(ASKED, &receiver.address("a"))).await;
    let (id, turn) = world.working("Go").await;
    world.asks(turn, form("Is the password hunter2?")).await;
    world.refresh().await;
    world.call().await;
    world.call().await;
    let calls = receiver.calls();
    assert_eq!((calls.len(), world.hooks().await), (1, (1, 0)));
    let call = &calls[0];
    event_message("EventOccurrence", &call.body);
    assert_eq!(call.body["name"], json!(ASKED));
    assert_eq!(call.body["data"], json!({ "request": id, "state": "input_required" }));
    assert_eq!(call.body["cursor"], call.body["eventId"]);
    assert_eq!(header(call, "content-type"), "application/json");
    assert_eq!(json!(header(call, "x-mcp-subscription-id")), hook["id"]);
    assert!(is_signed(call, 1) && !is_signed(call, 2));
    assert!(header(call, "webhook-id").len() > 30);
}

#[tokio::test]
async fn a_failed_call_is_repeated_and_the_cursor_stays_before_it() {
    let mut world = World::new().await;
    let mut receiver = Receiver::secure(&mut world).await;
    let client = world.serve().await;
    let asked = wanted(FINISHED, &receiver.address("a"));
    subscribe(&client, asked.clone()).await;
    receiver.answer_once(503);
    world.finished().await;
    world.call().await;
    world.finished().await;
    world.call().await;
    let calls = receiver.calls();
    let [failed, second] = calls.as_slice() else { panic!("{} calls", calls.len()) };
    let safe = number(&failed.body["eventId"]) - 1;
    assert_eq!(number(&second.body["cursor"]), safe, "or a client that starts again there misses one");
    let status = subscribe(&client, asked).await;
    assert_eq!(number(&status["cursor"]), safe);
    assert_ne!(header(failed, "webhook-id"), header(second, "webhook-id"));

    world.hub.store.clock.advance(10 * SECONDS);
    world.call().await;
    let again = receiver.calls().remove(0);
    assert_eq!(header(&again, "webhook-id"), header(failed, "webhook-id"));
    assert_eq!(again.body["eventId"], failed.body["eventId"]);
    assert_ne!(header(&again, "webhook-timestamp"), header(failed, "webhook-timestamp"));
    assert!(is_signed(&again, 1));
}

#[tokio::test]
async fn a_receiver_that_is_away_gets_everything_once_the_client_asks_again() {
    let mut world = World::new().await;
    let mut receiver = Receiver::secure(&mut world).await;
    let client = world.serve().await;
    let mut asked = wanted(FINISHED, &receiver.address("a"));
    asked["ttlMs"] = json!(null);
    subscribe(&client, asked.clone()).await;
    receiver.answer(500);
    world.finished().await;
    for _ in 0..8 {
        world.call().await;
        world.hub.store.clock.advance(2 * HOURS);
    }
    assert_eq!(receiver.calls().len(), 6, "at some time it gives up");
    world.finished().await;
    world.call().await;
    assert_eq!((receiver.calls().len(), world.hooks().await), (0, (1, 2)));
    receiver.answer(200);
    let status = subscribe(&client, asked.clone()).await["deliveryStatus"].clone();
    assert_eq!((&status["active"], &status["lastError"]), (&json!(false), &json!("http_5xx")));
    assert!(status["failedSince"].is_string());
    world.call().await;
    assert_eq!((receiver.calls().len(), world.hooks().await), (2, (1, 0)));
    let status = subscribe(&client, asked).await["deliveryStatus"].clone();
    assert_eq!((&status["active"], &status["lastError"]), (&json!(true), &json!(null)));
}

#[tokio::test]
async fn an_event_that_the_receiver_never_accepts_holds_up_no_others() {
    let mut world = World::new().await;
    let mut receiver = Receiver::secure(&mut world).await;
    let client = world.serve().await;
    let mut asked = wanted(FINISHED, &receiver.address("a"));
    asked["ttlMs"] = json!(null);
    subscribe(&client, asked).await;
    for refused in [410, 413] {
        receiver.answer_once(refused);
        world.finished().await;
        world.call().await;
        assert_eq!((receiver.calls().len(), world.hooks().await), (1, (1, 0)), "{refused} is final");
    }
    receiver.answer_once(400);
    world.finished().await;
    world.call().await;
    world.finished().await;
    world.call().await;
    for _ in 0..6 {
        receiver.answer_once(400);
        world.hub.store.clock.advance(2 * HOURS);
        world.call().await;
    }
    assert_eq!((receiver.calls().len(), world.hooks().await), (7, (1, 0)));
}

#[tokio::test]
async fn an_address_or_a_key_that_was_taken_back_counts_at_once() {
    let mut world = World::new().await;
    let mut receiver = Receiver::secure(&mut world).await;
    let client = world.serve().await;
    let asked = wanted(FINISHED, &receiver.address("a"));
    subscribe(&client, asked.clone()).await;
    world.finished().await;
    world.allow(Rights { callbacks: BTreeSet::new(), ..rights(world.machine) }).await;
    world.call().await;
    assert_eq!((receiver.calls().len(), world.hooks().await), (0, (0, 0)));

    receiver.allow(&world).await;
    subscribe(&client, asked).await;
    world.finished().await;
    world.take_back().await;
    world.call().await;
    world.call().await;
    let calls = receiver.calls();
    assert_eq!((calls.len(), world.hooks().await), (1, (0, 0)), "only that it has ended");
    event_message("WebhookTerminatedEnvelope", &calls[0].body);
    assert_eq!(calls[0].body["error"]["code"], json!(-32024));
    assert!(is_signed(&calls[0], 1) && header(&calls[0], "webhook-id").starts_with("msg_terminated_"));
}

#[tokio::test]
async fn neither_a_name_nor_a_redirect_leads_to_another_place() {
    let mut world = World::new().await;
    let mut receiver = Receiver::secure(&mut world).await;
    let client = world.serve().await;
    // In this world, that name leads to the receiver on this computer.
    let inside = receiver.address("a").replace("localhost", "agents.example.com");
    let callbacks = BTreeSet::from([inside.parse().unwrap(), receiver.address("b").parse().unwrap()]);
    world.allow(Rights { callbacks, ..rights(world.machine) }).await;
    let (inside, moved) = (wanted(FINISHED, &inside), wanted(FINISHED, &receiver.address("b")));
    subscribe(&client, inside.clone()).await;
    subscribe(&client, moved.clone()).await;
    receiver.answer(307);
    world.finished().await;
    world.call().await;
    assert_eq!(receiver.paths(), ["/hooks/b"]);
    let error = async |asked| subscribe(&client, asked).await["deliveryStatus"]["lastError"].clone();
    assert_eq!(error(inside).await, json!("connection_refused"), "and not what is wrong with it");
    assert_eq!(error(moved).await, json!("http_4xx"));
}

#[tokio::test]
async fn a_certificate_that_nobody_trusts_is_refused() {
    let mut world = World::new().await;
    let mut receiver = Receiver::secure(&mut world).await;
    world.outbound = huxflux_connections::Outbound::new().unwrap();
    let client = world.serve().await;
    let asked = wanted(FINISHED, &receiver.address("a"));
    subscribe(&client, asked.clone()).await;
    world.finished().await;
    world.call().await;
    assert!(receiver.calls().is_empty());
    assert_eq!(subscribe(&client, asked).await["deliveryStatus"]["lastError"], json!("tls_error"));
}

#[tokio::test]
async fn a_restart_in_the_middle_of_a_call_loses_nothing() {
    let mut world = World::new().await;
    let mut receiver = Receiver::secure(&mut world).await;
    let client = world.serve().await;
    subscribe(&client, wanted(FINISHED, &receiver.address("a"))).await;
    receiver.get_stuck(Some("/a"));
    world.finished().await;
    let (stop, service) = (CancellationToken::new(), Box::new(world.service()));
    let running = tokio::spawn(service.run(stop.clone()));
    receiver.wait_for("/a", 1).await;
    stop.cancel();
    running.await.unwrap().unwrap();
    receiver.get_stuck(None);
    world.call().await;
    let calls = receiver.calls();
    assert_eq!((calls.len(), world.hooks().await), (2, (1, 0)));
    assert_eq!(header(&calls[0], "webhook-id"), header(&calls[1], "webhook-id"), "so it can be told apart");
}

#[tokio::test]
async fn a_receiver_that_never_answers_holds_up_nobody() {
    const MANY: usize = 5;
    let mut world = World::new().await;
    let receiver = Receiver::secure(&mut world).await;
    let client = world.serve().await;
    let callbacks = BTreeSet::from([receiver.address("").parse().unwrap()]);
    let (other, key) = connect(&world.hub, Rights { callbacks, ..rights(world.machine) }).await;
    receiver.get_stuck(Some("/stuck"));
    let start = json!(world.last_events().await.to_string());
    let stuck = |number| wanted(FINISHED, &receiver.address(&format!("stuck{number}")));
    for number in 0..3 {
        subscribe(&client, stuck(number)).await;
    }
    subscribe(&client, wanted(FINISHED, &receiver.address("fine"))).await;
    world.follow_along();
    for _ in 0..MANY {
        world.finished().await;
    }
    receiver.wait_for("/fine", MANY).await;
    assert_eq!(receiver.count("/stuck"), 6, "two for each at once");

    for number in 3..5 {
        let mut late = stuck(number);
        late["cursor"] = start.clone();
        subscribe(&client, late).await;
    }
    receiver.wait_for("/stuck", 8).await;
    let theirs = world.client(&key).await;
    world.me = other;
    subscribe(&theirs, wanted(FINISHED, &receiver.address("theirs"))).await;
    world.finished().await;
    receiver.wait_for("/theirs", 1).await;
    assert_eq!(receiver.count("/stuck"), 8, "one connection has its own limit");
}

#[tokio::test]
async fn a_receiver_that_missed_too_much_is_told_so() {
    let mut world = World::new().await;
    let mut receiver = Receiver::secure(&mut world).await;
    let client = world.serve().await;
    let hook = subscribe(&client, wanted(FINISHED, &receiver.address("a"))).await;
    let id = hook["id"].as_str().unwrap().to_owned();
    let fill = "WITH RECURSIVE n (i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 1000)
                INSERT INTO connections_webhook_calls (webhook, id, seq, body, added_at_ms, due_at_ms)
                SELECT ?1, 'msg_' || i, 1, '{}', 0, 0 FROM n";
    world.run(move |tx| Ok(tx.connection().execute(fill, [id])?)).await.unwrap();
    world.finished().await;
    world.call().await;
    let calls = receiver.calls();
    assert_eq!(calls.len(), 1);
    event_message("WebhookGapEnvelope", &calls[0].body);
    assert!(number(&calls[0].body["cursor"]) > number(&hook["cursor"]));
    assert!(header(&calls[0], "webhook-id").starts_with("msg_gap_"));
}
