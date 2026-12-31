use crate::support::{hub, load, maker, package, push_next, run, uses};
use huxflux_artifacts::{Visitor, delete_version, history, manifest, shared_version};
use huxflux_commonartifacts::sha256;
use huxflux_kernel::FileHash;
use serde_json::Value;

#[tokio::test]
async fn a_version_with_a_password_goes_for_good() {
    let hub = hub();
    let maker = maker(&hub).await;
    let id = maker.page(&hub, "password").await.id;
    let read = move |connection: &_| manifest(connection, id, 1);
    let (_, sealed) = hub.read(read).await;
    let hash = sealed.id.clone();
    let delete =
        async |hash: String| run(&hub, move |tx| delete_version(tx, &Visitor::User, id, &hash)).await;
    assert_eq!(delete(hash.clone()).await, Err("version_in_use"));
    maker.next(&hub, id, 1, "clean").await.unwrap();
    delete(hash.clone()).await.unwrap();
    delete(hash.clone()).await.unwrap();
    assert_eq!(delete("a".repeat(64)).await, Err("version_not_found"));
    assert_eq!(uses(&hub, FileHash::of(b"password")).await, 0, "its file goes too");
    let asked = hash.clone();
    let gone = hub.store.read(move |connection| shared_version(connection, &Visitor::User, id, &asked)).await;
    assert_eq!(gone.unwrap_err().code(), "version_deleted");
    let entries = hub.read(move |connection| history(connection, &Visitor::User, id)).await;
    assert_eq!(entries.iter().map(|entry| entry.deleted).collect::<Vec<_>>(), [false, true]);

    // Neither an agent here nor another system brings it back.
    assert_eq!(maker.next(&hub, id, 2, "password").await, Err("version_deleted"));
    let clean = entries[0].id.clone();
    assert_eq!(sha256(sealed.json.as_bytes()), hash);
    package(&hub, "password", Value::Null).await;
    assert_eq!(push_next(&hub, Visitor::User, id, &clean, sealed.json).await, Err("version_deleted"));
    assert_eq!(load(&hub, id).await.artifact.version, 2);
}
