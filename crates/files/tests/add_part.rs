use huxflux_files::{Pixels, Who, file_for};
use huxflux_kernel::FileHash;

use crate::support::hub;

#[tokio::test]
async fn an_upload_continues_where_it_stopped() {
    let hub = hub().await;
    let hash = FileHash::of(b"hello world");
    let send = |range, content| hub.send(&hub.user, hash, range, content);
    assert_eq!(send("bytes 0-4/11", b"hello").await, Err("upload_not_started".into()));
    assert_eq!(hub.start(&hub.user, hash, 11).await, Ok((0, false)));
    assert_eq!(send("bytes 0-4/11", b"hello").await, Ok((5, false)));
    assert_eq!(send("bytes 0-4/11", b"hello").await, Err("wrong_start".into()), "it was sent again");
    assert_eq!(send("bytes 6-10/11", b"world").await, Err("wrong_start".into()), "a part is missing");
    assert_eq!(send("bytes 5-10/12", b" world").await, Err("wrong_size".into()));
    assert_eq!(send("bytes 5-9/11", b" world").await, Err("invalid_range".into()));
    assert_eq!(hub.get(&hub.user, hash).await.0, 404, "half a file can't be read");

    assert_eq!(hub.start(&hub.user, hash, 11).await, Ok((5, false)));
    assert_eq!(send("bytes 5-10/11", b" world").await, Ok((11, true)));
    assert_eq!(hub.get(&hub.user, hash).await, (200, b"hello world".to_vec()));
    assert_eq!(
        send("bytes 0-4/11", b"hello").await,
        Ok((11, true)),
        "someone sent the same at the same time"
    );
    assert_eq!(send("bytes 0-4/12", b"hello").await, Err("wrong_size".into()));
}

#[tokio::test]
async fn content_that_does_not_match_its_hash_is_thrown_away() {
    let hub = hub().await;
    let hash = FileHash::of(b"hello");
    hub.start(&hub.user, hash, 5).await.unwrap();
    assert_eq!(hub.send(&hub.user, hash, "bytes 0-4/5", b"jello").await, Err("wrong_hash".into()));
    assert_eq!(hub.on_disk().await, [""; 0]);
    hub.upload(&hub.user, b"hello").await;
}

#[tokio::test]
async fn of_two_equal_parts_at_once_one_is_added() {
    let hub = hub().await;
    let hash = FileHash::of(b"hello world");
    hub.start(&hub.user, hash, 11).await.unwrap();
    let send = || hub.send(&hub.user, hash, "bytes 0-4/11", b"hello");
    let answers = tokio::join!(send(), send(), send());
    let answers = [answers.0, answers.1, answers.2];
    assert_eq!(answers.iter().filter(|answer| answer.is_ok()).count(), 1, "{answers:?}");
    assert_eq!(hub.send(&hub.user, hash, "bytes 5-10/11", b" world").await, Ok((11, true)));
}

#[tokio::test]
async fn a_part_has_a_maximum_size() {
    let hub = hub().await;
    let content = vec![1; 4 * 1024 * 1024 + 1];
    let hash = FileHash::of(&content);
    hub.start(&hub.user, hash, content.len() as u64).await.unwrap();
    let range = format!("bytes 0-{}/{}", content.len() - 1, content.len());
    assert_eq!(hub.send(&hub.user, hash, &range, &content).await, Err("part_too_large".into()));
}

#[tokio::test]
async fn a_picture_that_comes_in_parts_has_its_size() {
    let hub = hub().await;
    let content = b"GIF89a\x80\x02\xe0\x01 and the rest";
    let hash = FileHash::of(content);
    hub.start(&hub.user, hash, 23).await.unwrap();
    hub.send(&hub.user, hash, "bytes 0-6/23", &content[..7]).await.unwrap();
    hub.send(&hub.user, hash, "bytes 7-22/23", &content[7..]).await.unwrap();
    let file = hub.inner.read(move |connection| file_for(connection, Who::User, hash)).await.unwrap();
    assert_eq!(file.media_type.as_deref(), Some("image/gif"));
    assert_eq!(file.pixels, Some(Pixels { width: 640, height: 480 }));
}
