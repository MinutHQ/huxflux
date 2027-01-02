use huxflux_kernel::FileHash;

use crate::support::{LIMITS, hub};

#[tokio::test]
async fn a_file_is_uploaded_once_and_only_its_owner_hears_that_it_is_there() {
    let hub = hub().await;
    let hash = hub.upload(&hub.user, b"hello").await;
    assert_eq!(hub.start(&hub.user, hash, 5).await, Ok((5, true)));

    let machine = &hub.machine.1;
    assert_eq!(hub.start(machine, hash, 5).await, Ok((0, false)));
    assert_eq!(hub.get(machine, hash).await.0, 404);
    assert_eq!(hub.send(machine, hash, "bytes 0-4/5", b"hello").await, Ok((5, true)));
    assert_eq!(hub.get(machine, hash).await, (200, b"hello".to_vec()));
    assert_eq!(hub.on_disk().await, [hash.to_string()]);
}

#[tokio::test]
async fn limits_count_everything_that_was_announced() {
    let hub = hub().await;
    let hash = |name: &str| FileHash::of(name.as_bytes());
    let start = |name, size| hub.start(&hub.user, hash(name), size);
    assert_eq!(start("a", LIMITS.max_file + 1).await, Err("file_too_large".into()));
    assert_eq!(start("a", u64::MAX).await, Err("file_too_large".into()));
    assert_eq!(start("a", LIMITS.max_file).await, Ok((0, false)));
    assert_eq!(start("a", LIMITS.max_file).await, Ok((0, false)), "the same upload counts once");
    assert_eq!(start("b", LIMITS.max_file).await, Err("storage_full".into()));
    assert_eq!(start("b", LIMITS.max_total - LIMITS.max_file).await, Ok((0, false)));
    assert_eq!(start("c", 1).await, Err("storage_full".into()));
}

#[tokio::test]
async fn an_empty_file_needs_no_parts() {
    let hub = hub().await;
    assert_eq!(hub.start(&hub.user, FileHash::of(b""), 0).await, Ok((0, true)));
    assert_eq!(hub.get(&hub.user, FileHash::of(b"")).await, (200, Vec::new()));
}

#[tokio::test]
async fn an_upload_that_was_complete_but_not_checked_is_finished() {
    let hub = hub().await;
    let hash = FileHash::of(b"hello");
    let left_behind = hub.unfinished().join(format!("{hash}-user"));
    tokio::fs::write(&left_behind, b"hello").await.unwrap();
    assert_eq!(hub.start(&hub.user, hash, 5).await, Ok((5, true)));

    let hash = FileHash::of(b"other");
    tokio::fs::write(hub.unfinished().join(format!("{hash}-user")), b"\0\0\0\0\0").await.unwrap();
    assert_eq!(hub.start(&hub.user, hash, 5).await, Ok((0, false)), "it was damaged, so it starts again");
    assert_eq!(hub.send(&hub.user, hash, "bytes 0-4/5", b"other").await, Ok((5, true)));
}

#[tokio::test]
async fn a_wrong_token_gets_nothing() {
    let hub = hub().await;
    let hash = hub.upload(&hub.user, b"hello").await;
    assert_eq!(hub.start("wrong", hash, 5).await, Err("unknown_client".into()));
    assert_eq!(hub.send("wrong", hash, "bytes 0-4/5", b"hello").await, Err("unknown_client".into()));
    assert_eq!(hub.get("wrong", hash).await.0, 401);
}
