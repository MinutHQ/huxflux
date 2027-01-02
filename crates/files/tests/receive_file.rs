use std::{io, sync::Arc};

use axum::body::Body;
use futures_util::{future::join_all, stream};
use huxflux_files::{Pixels, Who, file_for, receive_file};
use huxflux_kernel::FileHash;
use tokio::sync::Barrier;

use crate::support::{Hub, hub};

/// In pieces of this size, and cut off after `sent` bytes if that is less than all.
async fn receive(hub: &Hub, content: &[u8], hash: FileHash, size: u64, sent: usize) -> Result<(), String> {
    let pieces = content[..sent.min(content.len())].chunks(100_000).map(|piece| Ok(piece.to_vec()));
    let end = (sent < content.len()).then(|| Err(io::Error::other("cut off")));
    let body = Body::from_stream(stream::iter(pieces.chain(end).collect::<Vec<_>>()));
    let received = receive_file(&hub.inner.store, &hub.files, Who::User, hash, size, body).await;
    received.map_err(|error| error.code().into())
}

#[tokio::test]
async fn a_large_file_can_be_sent_again_after_it_was_cut_off() {
    let hub = hub().await;
    let content: Vec<u8> = (0..3_000_000_u32).map(|at| u8::try_from(at % 251).unwrap()).collect();
    let (hash, size) = (FileHash::of(&content), content.len() as u64);
    assert_eq!(receive(&hub, &content, hash, size, 2_500_000).await, Err("cut_off".into()));
    assert_eq!(hub.get(&hub.user, hash).await.0, 404);
    receive(&hub, &content, hash, size, usize::MAX).await.unwrap();
    assert_eq!(hub.get(&hub.user, hash).await, (200, content.clone()));
    receive(&hub, &content, hash, size, usize::MAX).await.unwrap();
}

#[tokio::test]
async fn the_same_file_can_arrive_many_times_at_once() {
    let hub = hub().await;
    let content = vec![7; 2_500_000];
    let hash = FileHash::of(&content);
    // One of them is wrong, and must not spoil the others.
    let wrong = vec![8; 2_500_000];
    // Nobody sends anything before all have begun. Otherwise the file can be here before the last one asks.
    let begun = Arc::new(Barrier::new(12));
    let all = (0..12).map(|at| {
        let (begun, content) = (Arc::clone(&begun), if at == 5 { wrong.clone() } else { content.clone() });
        let body = Body::from_stream(stream::once(async move {
            begun.wait().await;
            Ok::<_, io::Error>(content)
        }));
        receive_file(&hub.inner.store, &hub.files, Who::User, hash, 2_500_000, body)
    });
    let done = join_all(all).await;
    let refused: Vec<_> =
        done.into_iter().enumerate().filter_map(|(at, one)| Some((at, one.err()?.code()))).collect();
    assert_eq!(refused, [(5, "wrong_hash")]);
    assert_eq!(hub.get(&hub.user, hash).await, (200, content));
}

#[tokio::test]
async fn only_what_was_announced_is_accepted() {
    let hub = hub().await;
    let hash = FileHash::of(b"hello");
    assert_eq!(receive(&hub, b"jello", hash, 5, 5).await, Err("wrong_hash".into()));
    assert_eq!(receive(&hub, b"hello!", hash, 5, 6).await, Err("wrong_size".into()));
    assert_eq!(receive(&hub, b"hell", hash, 5, 4).await, Err("cut_off".into()));
    assert_eq!(receive(&hub, b"", hash, u64::MAX, 0).await, Err("file_too_large".into()));
    receive(&hub, b"hello", hash, 5, 5).await.unwrap();
    receive(&hub, b"", FileHash::of(b""), 0, 0).await.unwrap();
}

#[tokio::test]
async fn a_picture_has_its_size() {
    let hub = hub().await;
    let content = b"GIF89a\x80\x02\xe0\x01 and the rest";
    let hash = FileHash::of(content);
    receive(&hub, content, hash, content.len() as u64, usize::MAX).await.unwrap();
    let file = hub.inner.read(move |connection| file_for(connection, Who::User, hash)).await.unwrap();
    assert_eq!(file.pixels, Some(Pixels { width: 640, height: 480 }));
}
