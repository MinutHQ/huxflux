use huxflux_kernel::FileHash;

use crate::support::{DAY_MS, hub};

#[tokio::test]
async fn only_what_nothing_uses_is_removed_and_after_a_day() {
    let hub = hub().await;
    let (used, unused) = (hub.upload(&hub.user, b"used").await, hub.upload(&hub.user, b"unused").await);
    hub.keep(used, "msg").await.unwrap();
    hub.clean(DAY_MS / 2).await;
    assert_eq!(hub.on_disk().await.len(), 2);
    hub.clean(2 * DAY_MS).await;
    assert_eq!(hub.on_disk().await, [used.to_string()]);
    assert_eq!(hub.keep(unused, "msg").await.unwrap_err().code(), "file_not_found");
    assert_eq!(hub.start(&hub.user, unused, 6).await, Ok((0, false)), "it can be uploaded again");
}

#[tokio::test]
async fn a_file_that_a_client_was_told_is_here_stays_for_a_day() {
    let hub = hub().await;
    let hash = hub.upload(&hub.user, b"hello").await;
    let old = "UPDATE files SET touched_at_ms = 0";
    hub.inner.write(|tx| Ok(tx.connection().execute(old, [])?)).await.unwrap();
    assert_eq!(hub.start(&hub.user, hash, 5).await, Ok((5, true)));
    hub.clean(DAY_MS / 2).await;
    hub.keep(hash, "msg").await.unwrap();
}

#[tokio::test]
async fn an_upload_is_removed_when_nobody_continues_it() {
    let hub = hub().await;
    let hash = FileHash::of(b"hello world");
    hub.start(&hub.user, hash, 11).await.unwrap();
    hub.send(&hub.user, hash, "bytes 0-4/11", b"hello").await.unwrap();
    hub.clean(DAY_MS / 2).await;
    assert_eq!(hub.start(&hub.user, hash, 11).await, Ok((5, false)));
    hub.clean(2 * DAY_MS).await;
    assert_eq!(hub.on_disk().await, [""; 0]);
    assert_eq!(hub.send(&hub.user, hash, "bytes 5-10/11", b" world").await, Err("upload_not_started".into()));
}

#[tokio::test]
async fn cleaning_while_files_arrive_loses_none() {
    let hub = hub().await;
    let clean = async {
        for _ in 0..40 {
            hub.clean(2 * DAY_MS).await;
        }
    };
    let upload = async {
        for number in 0..40 {
            let content = format!("file {number}");
            let (hash, size) = (FileHash::of(content.as_bytes()), content.len());
            // Cleaning as if two days had passed may remove any step, and then it is repeated.
            loop {
                hub.start(&hub.user, hash, size as u64).await.unwrap_or_default();
                let range = format!("bytes 0-{}/{size}", size - 1);
                hub.send(&hub.user, hash, &range, content.as_bytes()).await.unwrap_or_default();
                if hub.keep(hash, "msg").await.is_ok() {
                    break;
                }
            }
            assert_eq!(hub.get(&hub.user, hash).await, (200, content.into_bytes()));
        }
    };
    tokio::join!(clean, upload);
    hub.clean(2 * DAY_MS).await;
    assert_eq!(hub.on_disk().await.len(), 40);
}
