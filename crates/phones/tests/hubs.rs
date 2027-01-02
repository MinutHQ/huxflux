use std::{sync::Arc, time::Duration};

use huxflux_kernel::NotificationId;
use reqwest::{RequestBuilder, StatusCode};
use tokio::{sync::Semaphore, time::timeout};

use crate::support::{Pair, SOON, World, hub, outcome, show, token};

#[tokio::test]
async fn only_the_hub_that_the_phone_named_can_send() {
    let world = World::start().await;
    let iphone = world.iphone(1).await;
    let stranger =
        Pair { hub: hub(), device: huxflux_testkit::Device::new(), endpoint: iphone.endpoint.clone() };
    assert_eq!(outcome(stranger.show().await), "given up");
    let unknown = Pair { endpoint: format!("{}/v1/push/{}", world.url, "A".repeat(43)), ..stranger };
    assert_eq!(outcome(unknown.show().await), "gone");
    assert_eq!(world.apple.received().len(), 0);
    assert_eq!(outcome(iphone.show().await), "sent", "and none of it counts against the hub");
}

#[tokio::test]
async fn a_hub_that_missed_the_answer_sends_nothing_twice() {
    let world = World::start().await;
    let (iphone, id) = (Arc::new(world.iphone(1).await), NotificationId::generate());
    let content = show(id, "Which one?");
    iphone.send(id, &content).await.unwrap();
    iphone.send(id, &content).await.unwrap();
    assert_eq!(world.apple.received().len(), 1);
    iphone.send(id, &show(id, "Something else")).await.unwrap();
    assert_eq!(world.apple.received().len(), 2);

    let failed = show(id, "Not sent yet");
    world.apple.fail(503, serde_json::Value::Null);
    assert_eq!(outcome(iphone.send(id, &failed).await), "again after 900");
    assert_eq!(outcome(iphone.send(id, &failed).await), "sent");
    assert_eq!(world.apple.received().len(), 4, "a failed one is not taken for sent");

    // The hub hangs up while Apple is still busy.
    let allowed = Arc::new(Semaphore::new(0));
    world.apple.wait_for(allowed.clone());
    let (sender, late) = (iphone.clone(), show(id, "Late"));
    let content = late.clone();
    let first = tokio::spawn(async move { sender.send(id, &content).await });
    let arrived = async {
        while world.apple.received().len() < 5 {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    };
    timeout(SOON, arrived).await.unwrap();
    first.abort();
    first.await.unwrap_err();
    assert_eq!(outcome(iphone.send(id, &late).await), "again after 10");
    allowed.add_permits(1);
    let done = async {
        while outcome(iphone.send(id, &late).await) != "sent" {
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
    };
    timeout(SOON, done).await.unwrap();
    assert_eq!(world.apple.received().len(), 5);
}

#[tokio::test]
async fn nobody_can_send_more_than_their_share() {
    let world = World::start().await;
    let (busy, quiet) = (world.iphone(1).await, world.iphone(2).await);
    for _ in 0..60 {
        assert_eq!(outcome(busy.show().await), "sent");
    }
    assert!(outcome(busy.show().await).starts_with("again after "));
    assert_eq!(world.apple.received().len(), 60);
    assert_eq!(outcome(quiet.show().await), "sent");
    world.clock.advance(Duration::from_secs(31));
    assert_eq!(outcome(busy.show().await), "sent");
}

#[tokio::test]
async fn what_is_not_an_encrypted_message_is_refused() {
    let world = World::start().await;
    let iphone = world.iphone(1).await;
    let mut encrypted = vec![0; 200];
    encrypted[20] = 65;
    let right = |body: &[u8]| {
        let request = world.http.post(&iphone.endpoint).header("content-encoding", "aes128gcm");
        request.header("ttl", "60").body(body.to_vec())
    };
    let status = async |request: RequestBuilder| request.send().await.unwrap().status();
    assert_eq!(status(right(&encrypted)).await, StatusCode::FORBIDDEN, "only the signature is missing");
    let post = || world.http.post(&iphone.endpoint).body(encrypted.clone());
    for (request, why) in [
        (right(b"Which one?"), "a text"),
        (right(&[b'x'; 200]), "a long text"),
        (post().header("ttl", "60"), "without its encoding"),
        (post().header("content-encoding", "aes128gcm"), "without its lifetime"),
        (right(&encrypted).header("topic", "a b"), "a wrong topic"),
        (right(&encrypted).header("topic", "a".repeat(33)), "a long topic"),
        (right(&encrypted).header("urgency", "now"), "a wrong urgency"),
    ] {
        assert_eq!(status(request).await, StatusCode::BAD_REQUEST, "{why}");
    }
    let large = [encrypted.clone(), vec![0; 2719]].concat();
    assert_eq!(status(right(&large)).await, StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(status(right(&vec![0; 100_000])).await, StatusCode::PAYLOAD_TOO_LARGE);
}

#[tokio::test]
async fn a_platform_that_is_off_is_tried_again_without_showing_the_phone() {
    let world = World::start().await;
    let iphone = world.iphone(1).await;
    world.apple.wait_for(Arc::new(Semaphore::new(0)));
    let failure = iphone.show().await.unwrap_err();
    assert!(!format!("{failure:?}").contains(&token(1)));
    assert_eq!(outcome(Err(failure)), "again after 30");
}
