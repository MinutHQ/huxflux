//! What an agent of this hub reaches of what a page saves.

use crate::support::{Maker, hub, maker, package, run, titled};
use huxflux_artifacts::{Copied, NewVersion, add_record, keep_copy, records, set_home_rights, worker_asks};
use huxflux_commonartifacts::{By, Right, Rights};
use huxflux_kernel::{ArtifactId, Result};
use huxflux_store::Tx;
use huxflux_testkit::Hub;
use serde_json::{Value, json};

async fn saving(hub: &Hub, maker: Maker) -> ArtifactId {
    let files = maker.send(hub, &[("index.html", b"1")]).await;
    let data = serde_json::from_value(json!({ "tasks": {} })).unwrap();
    maker.publish(hub, NewVersion { files, data, ..titled("Sales") }).await.unwrap().id
}

async fn adds(hub: &Hub, maker: Maker, key: &'static str) -> std::result::Result<(), &'static str> {
    let add = move |tx: &mut Tx<'_>| -> Result<()> {
        let (id, agent, _) = worker_asks(tx.connection(), maker.caller(), 1)?;
        add_record(tx, &agent, id, "tasks", Value::Null, key).map(drop)
    };
    run(hub, add).await
}

#[tokio::test]
async fn it_saves_only_what_every_home_of_the_artifact_allows() {
    let hub = hub();
    let maker = maker(&hub).await;
    let id = saving(&hub, maker).await;
    assert_eq!(adds(&hub, maker, "a").await, Ok(()));
    let allow = async |rights: &[Right]| {
        let rights: Rights = rights.iter().copied().collect();
        run(&hub, move |tx| set_home_rights(tx, id, &rights)).await.unwrap();
    };
    allow(&[Right::Read]).await;
    assert_eq!(adds(&hub, maker, "b").await, Err("not_allowed"));
    let list = move |connection: &_| {
        let (_, agent, _) = worker_asks(connection, maker.caller(), 1)?;
        records(connection, &agent, id, "tasks", None)
    };
    assert_eq!(hub.read(list).await.items.len(), 1);
    allow(&[]).await;
    assert!(hub.store.read(list).await.is_err());
    allow(&[Right::Read, Right::Use, Right::Write]).await;
    assert_eq!(adds(&hub, maker, "c").await, Ok(()));
}

#[tokio::test]
async fn it_reaches_nothing_of_a_version_that_it_can_not_see() {
    let hub = hub();
    let maker = maker(&hub).await;
    let id = saving(&hub, maker).await;
    let copied = Copied {
        artifact: Some(id),
        manifest: package(&hub, "2", json!({ "tasks": {} })).await,
        by: By::default(),
        agents: Rights::default(),
    };
    run(&hub, move |tx| keep_copy(tx, copied)).await.unwrap();
    assert_eq!(adds(&hub, maker, "a").await, Err("newer_elsewhere"));
}
