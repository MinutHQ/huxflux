use crate::server::Server;
use aws_lc_rs::hmac::{HMAC_SHA256, Key, verify};
use base64::{Engine, prelude::BASE64_STANDARD};
use huxflux_kernel::NotificationId;
use huxflux_notifications::{Content, Way};
use huxflux_push::Webhook;
use serde_json::{Value, json};

#[tokio::test]
async fn a_webhook_gets_signed_json() {
    let server = Server::start(204, None).await;
    let (webhook, id) = (Webhook::new().unwrap(), NotificationId::generate());
    let accepted = webhook.accept(json!({ "url": server.url })).unwrap();
    for _ in 0..2 {
        webhook.send(&accepted.saved, id, &Content::TakeBack { id }).await.unwrap();
    }
    let received = server.received();
    assert_eq!(received[0].header("webhook-id"), received[1].header("webhook-id"));
    let content: Value = serde_json::from_slice(&received[0].body).unwrap();
    assert_eq!(content, json!({ "action": "take_back", "id": id }));

    let secret = accepted.secret.unwrap();
    let key = BASE64_STANDARD.decode(secret.strip_prefix("whsec_").unwrap()).unwrap();
    let signature = received[0].header("webhook-signature").strip_prefix("v1,").unwrap();
    let start = format!("{}.{}.", received[0].header("webhook-id"), received[0].header("webhook-timestamp"));
    let signed = [start.as_bytes(), &received[0].body].concat();
    let key = Key::new(HMAC_SHA256, &key);
    verify(&key, &signed, &BASE64_STANDARD.decode(signature).unwrap()).unwrap();
}
