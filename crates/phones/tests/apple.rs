use std::time::Duration;

use axum::http::Version;
use huxflux_kernel::NotificationId;
use huxflux_notifications::Content;
use serde_json::{Value, json};

use crate::support::{APP, World, outcome, show, token};

#[tokio::test]
async fn the_phone_gets_the_encrypted_text_and_a_fallback() {
    let world = World::start().await;
    let (iphone, id) = (world.iphone(1).await, NotificationId::generate());
    iphone.send(id, &show(id, "Which one?")).await.unwrap();
    let request = world.apple.last();
    assert_eq!(
        (request.version, request.path.as_str()),
        (Version::HTTP_2, &*format!("/3/device/{}", token(1)))
    );
    let header = |name| request.header(name);
    assert_eq!((header("apns-topic"), header("apns-push-type")), (APP, "alert"));
    assert_eq!((header("apns-priority"), header("content-type")), ("10", "application/json"));
    assert_eq!(header("apns-collapse-id"), id.to_string().trim_start_matches("ntf_"));
    let (signed, claims) = request.token();
    assert_eq!(
        (&signed["alg"], &signed["kid"], &claims["iss"]),
        (&json!("ES256"), &json!("KEY1"), &json!("TEAM"))
    );
    let ends = header("apns-expiration").parse::<i64>().unwrap() - claims["iat"].as_i64().unwrap();
    assert_eq!(ends, 86_400);
    let body = request.json();
    assert_eq!(body["aps"]["alert"], json!({ "body": "Something needs you" }));
    assert_eq!(body["aps"]["mutable-content"], 1);
    assert!(!String::from_utf8_lossy(&request.body).contains("Which"));
    assert_eq!(iphone.read(&body["huxflux"])["text"], "Which one?");
}

#[tokio::test]
async fn the_largest_and_the_smallest_text_fit_and_look_alike() {
    let world = World::start().await;
    let (iphone, id) = (world.iphone(1).await, NotificationId::generate());
    let overhead = show(id, "").to_json().len();
    let largest = "x".repeat(huxflux_notifications::MAX_BYTES - overhead);
    for text in ["", "Which one?", &"x".repeat(1500), &largest] {
        iphone.send(id, &show(id, text)).await.unwrap();
        assert_eq!(iphone.read(&world.apple.last().json()["huxflux"])["text"], text);
    }
    iphone.send(id, &Content::TakeBack { id }).await.unwrap();
    let mut sizes: Vec<_> = world.apple.received().iter().map(|request| request.body.len()).collect();
    assert!(sizes.iter().all(|size| *size <= 4096), "{sizes:?}");
    let silent = sizes.pop();
    assert_eq!(sizes[0], sizes[1]);
    assert_eq!(sizes[2], sizes[3]);
    assert!(silent < Some(sizes[0]));
}

#[tokio::test]
async fn taking_back_is_silent_and_never_pushes_out_what_the_user_has_to_see() {
    let world = World::start().await;
    let iphone = world.iphone(1).await;
    iphone.take_back().await.unwrap();
    let request = world.apple.last();
    let header = |name| request.header(name);
    assert_eq!((header("apns-push-type"), header("apns-priority")), ("background", "5"));
    assert_eq!((header("apns-expiration"), header("apns-collapse-id")), ("0", ""));
    assert_eq!(request.json()["aps"], json!({ "content-available": 1 }));

    iphone.take_back().await.unwrap();
    let id = NotificationId::generate();
    let last = Content::TakeBack { id };
    iphone.send(id, &last).await.unwrap();
    for _ in 0..3 {
        assert_eq!(outcome(iphone.take_back().await), "skipped", "Apple advises at most three each hour");
        assert_eq!(outcome(iphone.send(id, &last).await), "sent", "this one was");
    }
    assert_eq!(world.apple.received().len(), 3);
    iphone.show().await.unwrap();
    assert_eq!(world.apple.last().header("apns-push-type"), "alert");
    world.clock.advance(Duration::from_mins(21));
    iphone.take_back().await.unwrap();
    assert_eq!(world.apple.received().len(), 5);
}

#[tokio::test]
async fn each_answer_of_apple_has_its_consequence() {
    let world = World::start().await;
    for (number, (status, reason, expected)) in (1..).zip([
        (400, "BadDeviceToken", "gone"),
        (400, "DeviceTokenNotForTopic", "gone"),
        (410, "Unregistered", "gone"),
        (410, "ExpiredToken", "gone"),
        (400, "BadCollapseId", "given up"),
        (413, "PayloadTooLarge", "given up"),
        (400, "TopicDisallowed", "again after 900"),
        (403, "InvalidProviderToken", "again after 900"),
        (403, "BadEnvironmentKeyIdInToken", "again after 900"),
        (429, "TooManyRequests", "again after 60"),
        (429, "TooManyProviderTokenUpdates", "again after 900"),
        (500, "InternalServerError", "again after 900"),
        (503, "Shutdown", "again after 900"),
    ]) {
        let iphone = world.iphone(number).await;
        world.apple.fail(status, json!({ "reason": reason }));
        let before = world.apple.received().len();
        assert_eq!(outcome(iphone.show().await), expected, "{reason}");
        let next = if expected == "gone" { "gone" } else { "sent" };
        assert_eq!(outcome(iphone.show().await), next, "{reason}");
        let asked = world.apple.received().len() - before;
        assert_eq!(asked, if expected == "gone" { 1 } else { 2 }, "nothing is repeated here: {reason}");
    }
}

#[tokio::test]
async fn an_app_that_was_installed_again_is_not_gone() {
    let world = World::start().await;
    let iphone = world.iphone(1).await;
    world.apple.fail(410, json!({ "reason": "Unregistered", "timestamp": 1000 }));
    assert_eq!(outcome(iphone.show().await), "again after 60");
    assert_eq!(outcome(iphone.show().await), "sent");
    let later = json!({ "reason": "Unregistered", "timestamp": 9_999_999_999_999_i64 });
    world.apple.fail(410, later);
    assert_eq!(outcome(iphone.show().await), "gone");
}

#[tokio::test]
async fn the_signature_is_renewed_as_often_as_apple_wants() {
    let world = World::start().await;
    let iphone = world.iphone(1).await;
    let signed_at = || world.apple.last().token().1["iat"].as_i64().unwrap();
    iphone.show().await.unwrap();
    let first = signed_at();
    world.clock.advance(Duration::from_mins(44));
    iphone.show().await.unwrap();
    assert_eq!(signed_at(), first);
    let expired: Value = json!({ "reason": "ExpiredProviderToken" });
    world.apple.fail(403, expired.clone());
    assert_eq!(outcome(iphone.show().await), "sent", "with a new signature");
    assert!(signed_at() >= first + 44 * 60);
    // A clock that is wrong must not lead to more new ones than Apple allows.
    world.apple.fail(403, expired);
    assert_eq!(outcome(iphone.show().await), "again after 900");
    world.clock.advance(Duration::from_mins(46));
    iphone.show().await.unwrap();
    assert!(signed_at() >= first + 90 * 60);
}

#[tokio::test]
async fn builds_for_development_go_to_the_sandbox() {
    let world = World::start().await;
    let phone = json!({ "platform": "apple", "token": token(1), "sandbox": true });
    world.pair(phone).await.show().await.unwrap();
    assert_eq!(world.apple.received().len(), 0);
    assert_eq!(world.sandbox.last().token().0["kid"], "KEY2");
}
