use huxflux_files::{Who, save_file};
use huxflux_kernel::{Error, Result};

use crate::support::{DAY_MS, hub};

#[tokio::test]
async fn it_is_stored_once_and_kept() {
    let hub = hub().await;
    for used_by in ["one", "two", "one"] {
        let files = hub.files.clone();
        let save = move |tx: &mut huxflux_store::Tx<'_>| save_file(tx, &files, b"GIF89a", Who::User, used_by);
        let file = hub.inner.write(save).await.unwrap();
        assert_eq!(file.media_type.as_deref(), Some("image/gif"));
        hub.clean(2 * DAY_MS).await;
        assert_eq!(hub.get(&hub.user, file.hash).await, (200, b"GIF89a".to_vec()));
        assert_eq!(hub.on_disk().await, [file.hash.to_string()]);
    }
}

#[tokio::test]
async fn nothing_is_left_when_the_change_that_needed_it_fails() {
    let hub = hub().await;
    let files = hub.files.clone();
    let failed: Result<()> = hub
        .inner
        .write(move |tx| {
            save_file(tx, &files, b"hello", Who::User, "one")?;
            Err(Error::conflict("test", "undone"))
        })
        .await;
    assert!(failed.is_err());
    hub.clean(0).await;
    assert_eq!(hub.on_disk().await, [""; 0]);
}
