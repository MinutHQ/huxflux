use huxflux_files::{keep_picture, uses_of};
use huxflux_kernel::FileHash;

use crate::support::hub;

#[tokio::test]
async fn only_a_small_picture_is_kept() {
    let hub = hub().await;
    let mut big = b"GIF89a".to_vec();
    let picture = hub.upload(&hub.user, &big).await;
    let text = hub.upload(&hub.user, b"<svg onload=alert(1)>").await;
    big.resize(1024 * 1024 + 1, 0);
    let big = hub.upload(&hub.user, &big).await;
    let of_machine = hub.upload(&hub.machine.1, b"GIF89a of a machine").await;
    for (hash, expected) in [
        (picture, Ok(())),
        (text, Err("not_a_picture")),
        (big, Err("not_a_picture")),
        (of_machine, Err("file_not_found")),
        (FileHash::of(b"missing"), Err("file_not_found")),
    ] {
        let kept = hub.inner.write(move |tx| keep_picture(tx, hash, "connection:one")).await;
        assert_eq!(kept.map_err(|error| error.code()), expected);
    }
    let used = async |hash| hub.inner.read(move |connection| uses_of(connection, hash)).await;
    assert_eq!(used(picture).await, ["connection:one"]);
    assert_eq!(used(text).await, [""; 0], "what was refused isn't kept");
}
