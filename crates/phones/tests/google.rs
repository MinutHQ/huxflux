use std::time::Duration;

use serde_json::{Value, json};

use crate::support::{APP, World, outcome, parts};

fn problem(code: &str) -> Value {
    let kind = "type.googleapis.com/google.firebase.fcm.v1.FcmError";
    json!({ "error": { "status": "X", "details": [{ "@type": kind, "errorCode": code }] } })
}

#[tokio::test]
async fn the_phone_gets_only_the_encrypted_text() {
    let world = World::start().await;
    let android = world.android().await;
    android.show().await.unwrap();
    let request = world.google.last();
    assert_eq!(request.path, "/v1/projects/example/messages:send");
    assert_eq!(request.header("authorization"), "Bearer access-1");
    let message = &request.json()["message"];
    assert_eq!(message["token"], "google-token-of-a-phone:1_2");
    let expected = json!({ "priority": "high", "ttl": "86400s", "restricted_package_name": APP });
    assert_eq!(message["android"], expected);
    assert_eq!(message.get("notification"), None, "or Google would show it itself");
    assert_eq!(android.read(&message["data"]["huxflux"])["text"], "Which one?");

    android.take_back().await.unwrap();
    let message = &world.google.last().json()["message"];
    assert_eq!(message["android"]["priority"], "normal");
    assert_eq!(android.read(&message["data"]["huxflux"])["action"], "take_back");
}

#[tokio::test]
async fn it_signs_in_once_for_many_messages_and_again_in_time() {
    let world = World::start().await;
    let android = world.android().await;
    android.show().await.unwrap();
    android.show().await.unwrap();
    let [sign_in] = world.google.sign_ins().try_into().unwrap();
    let (header, claims) = parts(sign_in.split_once("&assertion=").unwrap().1);
    assert_eq!((&header["alg"], &claims["iss"]), (&json!("RS256"), &json!("push@example.com")));
    assert_eq!(claims["scope"], "https://www.googleapis.com/auth/firebase.messaging");
    world.clock.advance(Duration::from_mins(56));
    android.show().await.unwrap();
    assert_eq!(world.google.last().header("authorization"), "Bearer access-2");

    world.google.fail(401, json!({}));
    assert_eq!(outcome(android.show().await), "sent", "after signing in again");
    assert_eq!(world.google.sign_ins().len(), 3);
    world.google.fail(401, json!({}));
    world.google.fail(401, json!({}));
    assert_eq!(outcome(android.show().await), "again after 900");
    world.google.fail(401, json!({}));
    world.google.fail_sign_in(400);
    assert_eq!(outcome(android.show().await), "again after 900");
}

#[tokio::test]
async fn each_answer_of_google_has_its_consequence() {
    let world = World::start().await;
    let field = |name: &str| {
        let mut body = problem("INVALID_ARGUMENT");
        let violation = json!({ "fieldViolations": [{ "field": name }] });
        body["error"]["details"].as_array_mut().unwrap().push(violation);
        body
    };
    for (status, body, expected) in [
        (404, problem("UNREGISTERED"), "gone"),
        (403, problem("SENDER_ID_MISMATCH"), "gone"),
        (400, field("message.token"), "gone"),
        (400, field("message.data"), "given up"),
        (400, problem("INVALID_ARGUMENT"), "given up"),
        (404, json!({}), "again after 900"),
        (403, json!({}), "again after 900"),
        (429, problem("QUOTA_EXCEEDED"), "again after 60"),
        (500, problem("INTERNAL"), "again after 60"),
        (503, problem("UNAVAILABLE"), "again after 60"),
    ] {
        let android = world.android().await;
        world.google.fail(status, body.clone());
        assert_eq!(outcome(android.show().await), expected, "{status} {body}");
        let next = if expected == "gone" { "gone" } else { "sent" };
        assert_eq!(outcome(android.show().await), next, "{status} {body}");
    }
    world.google.fail_after(503, 7);
    assert_eq!(outcome(world.android().await.show().await), "again after 7");
}
