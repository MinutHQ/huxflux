use crate::{
    add_record::add,
    support::{guest, hub, pushed, run, system},
};
use huxflux_artifacts::{RecordChange, Visitor, change_record, remove_record};
use huxflux_commonartifacts::Right;
use serde_json::json;

#[tokio::test]
async fn a_change_needs_the_newest_state() {
    let hub = hub();
    let id = pushed(&hub, "1", json!({ "tasks": { "change": "all" }, "votes": {} })).await;
    let task = add(&hub, Visitor::USER, id, "tasks", json!("open"), "a").await.unwrap();
    let change = async |visitor: Visitor, collection: &'static str, record: &str, rev| {
        let change = RecordChange { record: record.to_owned(), rev, value: json!("done") };
        let change = run(&hub, move |tx| change_record(tx, &visitor, id, collection, change));
        change.await.map(|record| (record.rev, record.changed_by.unwrap().agent.map(|agent| agent.name)))
    };
    assert_eq!(change(guest(), "tasks", &task.id, 1).await, Ok((2, Some("Report".into()))));
    assert_eq!(change(Visitor::USER, "tasks", &task.id, 1).await, Err("record_changed"));
    assert_eq!(change(Visitor::USER, "tasks", &task.id, 2).await, Ok((3, None)));
    assert_eq!(change(Visitor::USER, "votes", &task.id, 3).await, Err("record_not_found"));
    let vote = add(&hub, Visitor::USER, id, "votes", json!("yes"), "a").await.unwrap();
    assert_eq!(change(guest(), "votes", &vote.id, 1).await, Err("not_allowed"), "the person did that");

    let reader = system(&hub, &[Right::Read]).await;
    assert_eq!(change(reader.clone(), "votes", &vote.id, 1).await, Err("not_allowed"), "also not their own");
    let voter = system(&hub, &[Right::Read, Right::Use]).await;
    assert_eq!(change(voter, "votes", &vote.id, 1).await, Ok((2, None)));
    let remove = run(&hub, move |tx| remove_record(tx, &reader, id, "votes", &vote.id)).await;
    assert_eq!(remove, Err("not_allowed"));
}
