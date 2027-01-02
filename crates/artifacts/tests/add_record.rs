use crate::support::{guest, hub, package, push_next, pushed, run};
use huxflux_artifacts::{Visitor, add_record, record_changes, records, shared_artifact};
use huxflux_commonartifacts::Record;
use huxflux_kernel::ArtifactId;
use huxflux_testkit::Hub;
use serde_json::{Value, json};

pub(crate) async fn add(
    hub: &Hub,
    visitor: Visitor,
    id: ArtifactId,
    collection: &'static str,
    value: Value,
    key: &'static str,
) -> Result<Record, &'static str> {
    run(hub, move |tx| add_record(tx, &visitor, id, collection, value, key)).await.map(|(record, _)| record)
}

pub(crate) async fn values(
    hub: &Hub,
    visitor: Visitor,
    id: ArtifactId,
    collection: &'static str,
) -> Vec<Value> {
    let found = hub.read(move |connection| records(connection, &visitor, id, collection, None)).await;
    found.items.into_iter().map(|record| record.value).collect()
}

#[tokio::test]
async fn the_same_key_adds_one_record_and_everyone_hears_of_it() {
    let hub = hub();
    let id = pushed(&hub, "1", json!({ "list": {} })).await;
    let start = hub.read(move |connection| records(connection, &Visitor::USER, id, "list", None)).await;
    let first = add(&hub, Visitor::USER, id, "list", json!("milk"), "a").await.unwrap();
    let again = add(&hub, Visitor::USER, id, "list", json!("milk"), "a").await.unwrap();
    assert_eq!(first, again);
    let by = add(&hub, guest(), id, "list", json!("eggs"), "b").await.unwrap().by;
    assert_eq!((by.agent.unwrap().name, by.person), ("Report".into(), first.by.person));
    assert_eq!(values(&hub, Visitor::USER, id, "list").await, [json!("milk"), json!("eggs")]);
    let after = start.after.unwrap();
    let news =
        hub.read(move |connection| record_changes(connection, &guest(), id, "list", &after)).await.changed;
    assert_eq!(news.len(), 2);
    assert_eq!(add(&hub, Visitor::USER, id, "other", json!(1), "c").await, Err("collection_not_found"));
    let large = json!("a".repeat(64 * 1024));
    assert_eq!(add(&hub, Visitor::USER, id, "list", large, "d").await, Err("too_large"));
    let events = hub.events_about(&format!("artifact:{id}")).await;
    assert_eq!(events.iter().filter(|kind| *kind == "artifact.data_changed").count(), 2);
}

#[tokio::test]
async fn a_used_key_says_the_same_whatever_it_was_for() {
    let hub = hub();
    let id = pushed(&hub, "1", json!({ "answers": { "see": "own" } })).await;
    add(&hub, Visitor::USER, id, "answers", json!("private"), "a").await.unwrap();
    let again = async |visitor, value| add(&hub, visitor, id, "answers", json!(value), "a").await.map(drop);
    assert_eq!(again(Visitor::USER, "other").await, Err("key_reused"));
    assert_eq!(again(guest(), "other").await, Err("key_reused"));
    assert_eq!(again(guest(), "private").await, Err("key_reused"), "the agent can't see it");
}

#[tokio::test]
async fn a_person_has_one_vote_also_through_an_agent() {
    let hub = hub();
    let id = pushed(&hub, "1", json!({ "votes": { "onePerPerson": true, "see": "own" } })).await;
    add(&hub, Visitor::USER, id, "votes", json!("yes"), "a").await.unwrap();
    assert_eq!(add(&hub, guest(), id, "votes", json!("no"), "b").await, Err("one_per_person"));
    assert_eq!(add(&hub, Visitor::USER, id, "votes", json!("no"), "c").await, Err("one_per_person"));
}

#[tokio::test]
async fn what_was_promised_to_stay_with_its_person_does() {
    let hub = hub();
    let id = pushed(&hub, "1", json!({ "answers": { "see": "own" } })).await;
    add(&hub, Visitor::USER, id, "answers", json!("private"), "a").await.unwrap();
    let hidden = async |visitor| values(&hub, visitor, id, "answers").await;
    assert_eq!(hidden(Visitor::USER).await, [json!("private")]);
    let events = hub.read(|connection| {
        let sql = "SELECT group_concat(data) FROM events";
        Ok(connection.query_row(sql, [], |row| row.get::<_, String>(0))?)
    });
    assert!(!events.await.contains("private"), "events go to everyone");
    see(&hub, id, "all").await;
    add(&hub, Visitor::USER, id, "answers", json!("public"), "b").await.unwrap();
    assert_eq!(own(&hub).await, "1,0", "a later version doesn't show what is there already");
    see(&hub, id, "own").await;
    see(&hub, id, "all").await;
    assert_eq!(own(&hub).await, "1,1", "what was hidden once stays hidden");
}

/// Publishes a version whose answers these can see.
async fn see(hub: &Hub, id: ArtifactId, who: &str) {
    let current = hub.read(move |connection| shared_artifact(connection, &Visitor::USER, id)).await.current;
    let next = package(hub, who, json!({ "answers": { "see": who } })).await;
    push_next(hub, Visitor::USER, id, &current, next).await.unwrap();
}

/// For each record, whether only its person may see it.
async fn own(hub: &Hub) -> String {
    hub.read(|connection| {
        let sql =
            "SELECT group_concat(only_own) FROM (SELECT only_own FROM artifacts_records ORDER BY number)";
        Ok(connection.query_row(sql, [], |row| row.get(0))?)
    })
    .await
}
