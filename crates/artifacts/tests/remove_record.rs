use crate::{
    add_record::{add, values},
    support::{guest, hub, pushed, run},
};
use huxflux_artifacts::{Visitor, forget_removed_records, record_changes, remove_record};
use huxflux_commonartifacts::Record;
use huxflux_testkit::Hub;
use serde_json::json;

#[tokio::test]
async fn whoever_follows_hears_of_a_removed_record_for_a_while() {
    let hub = hub();
    let id = pushed(&hub, "1", json!({ "list": {} })).await;
    let remove = async |hub: &Hub, visitor: Visitor, record: &Record| {
        let record = record.id.clone();
        run(hub, move |tx| remove_record(tx, &visitor, id, "list", &record)).await
    };
    let first = add(&hub, Visitor::USER, id, "list", json!(1), "a").await.unwrap();
    let after = async |after: &'static str| {
        let read = move |connection: &_| record_changes(connection, &Visitor::USER, id, "list", after);
        hub.store.read(read).await.map(|news| news.removed).map_err(|error| error.code())
    };
    assert_eq!(after("1").await, Ok(vec![]));
    remove(&hub, Visitor::USER, &first).await.unwrap();
    assert_eq!(remove(&hub, Visitor::USER, &first).await, Err("record_not_found"));
    assert_eq!(after("1").await, Ok(vec![first.id]));
    assert_eq!(values(&hub, Visitor::USER, id, "list").await.len(), 0);
    run(&hub, |tx| forget_removed_records(tx, i64::MAX)).await.unwrap();
    assert_eq!(after("1").await, Err("changes_forgotten"));
    assert_eq!(after("2").await, Ok(vec![]));

    let own = add(&hub, guest(), id, "list", json!(2), "b").await.unwrap();
    remove(&hub, guest(), &own).await.unwrap();
}
