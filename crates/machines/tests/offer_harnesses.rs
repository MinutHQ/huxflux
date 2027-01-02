use crate::support::{Hub, Link, hub};
use huxflux_kernel::SpoolId;
use huxflux_machines::offer_harnesses;
use huxflux_protocol::{HubMessage, RunnerCommand, SET_HARNESSES};
use serde_json::{Value, json};

async fn offer(hub: &Hub, harnesses: Vec<Value>) {
    hub.write(move |tx| offer_harnesses(tx, harnesses)).await.unwrap();
}

async fn command(link: &mut Link) -> RunnerCommand {
    match link.hear().await {
        HubMessage::Command(command) => command,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_machine_is_told_only_when_the_list_changed() {
    let hub = hub();
    let ((machine, _), spool) = (hub.pair("laptop").await, SpoolId::generate());
    let (mut link, _) = hub.connect(machine, spool, 0).await;
    let list = vec![json!({ "name": "mine" })];
    offer(&hub, Vec::new()).await;
    offer(&hub, list.clone()).await;
    offer(&hub, list.clone()).await;
    offer(&hub, Vec::new()).await;
    let first = command(&mut link).await;
    assert_eq!((first.kind.as_str(), first.data), (SET_HARNESSES, json!({ "harnesses": list })));
    assert_eq!(command(&mut link).await.data, json!({ "harnesses": [] }));
    let waiting: Vec<i64> = hub.rows("SELECT count(*) FROM machines_commands").await;
    assert_eq!(waiting, [2]);
}

#[tokio::test]
async fn a_runner_with_new_storage_is_told_again() {
    let hub = hub();
    let ((machine, _), spool) = (hub.pair("laptop").await, SpoolId::generate());
    let list = vec![json!({ "name": "mine" })];
    let sent = "SELECT count(*) FROM machines_commands";
    let _link = hub.connect(machine, spool, 0).await;
    offer(&hub, list.clone()).await;
    let _link = hub.connect(machine, spool, 0).await;
    offer(&hub, list.clone()).await;
    assert_eq!(hub.rows::<i64>(sent).await, [1]);
    let _link = hub.connect(machine, SpoolId::generate(), 0).await;
    offer(&hub, list).await;
    assert_eq!(hub.rows::<i64>(sent).await, [2]);
}

#[tokio::test]
async fn one_that_forgot_is_also_told_that_there_are_none_left() {
    let hub = hub();
    let (machine, _) = hub.pair("laptop").await;
    let _link = hub.connect(machine, SpoolId::generate(), 0).await;
    offer(&hub, vec![json!({ "name": "mine" })]).await;
    let _link = hub.connect(machine, SpoolId::generate(), 0).await;
    offer(&hub, Vec::new()).await;
    assert_eq!(hub.rows::<i64>("SELECT count(*) FROM machines_commands").await, [2]);
}
