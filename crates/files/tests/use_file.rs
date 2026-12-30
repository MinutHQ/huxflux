use huxflux_files::{Who, use_file};
use huxflux_kernel::FileHash;

use crate::support::hub;

#[tokio::test]
async fn the_reader_gets_access_only_from_an_owner() {
    let hub = hub().await;
    let hash = hub.upload(&hub.user, b"GIF89a").await;
    let (machine, token) = (Who::Machine(hub.machine.0), &hub.machine.1);
    let steal = hub.inner.write(move |tx| use_file(tx, machine, hash, &[machine], "msg")).await;
    assert_eq!(steal.unwrap_err().code(), "file_not_found");
    assert_eq!(hub.get(token, hash).await.0, 404);

    let file = hub.inner.write(move |tx| use_file(tx, Who::User, hash, &[machine], "msg")).await.unwrap();
    assert_eq!((file.size, file.media_type.as_deref()), (6, Some("image/gif")));
    assert_eq!(hub.get(token, hash).await, (200, b"GIF89a".to_vec()));
}

#[tokio::test]
async fn a_file_that_is_not_here_can_not_be_used() {
    let hub = hub().await;
    let hash = FileHash::of(b"hello world");
    hub.start(&hub.user, hash, 11).await.unwrap();
    hub.send(&hub.user, hash, "bytes 0-4/11", b"hello").await.unwrap();
    assert_eq!(hub.keep(hash, "msg").await.unwrap_err().code(), "file_not_found");
}
