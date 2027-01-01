use crate::server::Server;
use huxflux_kernel::NotificationId;
use huxflux_notifications::{Content, Failure, Way};
use huxflux_push::{HubKey, WebPush};
use huxflux_testkit::Device;
use serde_json::{Value, json};

fn hub() -> WebPush {
    WebPush::new(HubKey::new(&HubKey::generate().unwrap(), "https://example.com").unwrap()).unwrap()
}

fn show(id: NotificationId) -> Content {
    let (title, text) = ("ann".into(), "Which one?".into());
    Content::Show { id, title, text, count: 1, notices: Vec::new() }
}

async fn send(server: &Server) -> Result<(), Failure> {
    let (hub, id) = (hub(), NotificationId::generate());
    let address = Device::new().subscription(&server.url);
    hub.send(&hub.accept(address).unwrap().saved, id, &show(id)).await
}

#[tokio::test]
async fn only_the_device_can_read_what_is_sent() {
    let server = Server::start(201, None).await;
    let (hub, device, id) = (hub(), Device::new(), NotificationId::generate());
    let address = hub.accept(device.subscription(&format!("{}/send/1", server.url))).unwrap().saved;
    hub.send(&address, id, &show(id)).await.unwrap();
    hub.send(&address, id, &Content::TakeBack { id }).await.unwrap();

    let [shown, taken_back] = server.received().try_into().unwrap();
    let body = String::from_utf8_lossy(&shown.body).into_owned();
    assert!(!body.contains("Which one?") && !body.contains("ann"));
    let content = device.decrypt(&shown.body);
    assert_eq!((&content["action"], &content["text"]), (&json!("show"), &json!("Which one?")));
    assert_eq!(device.decrypt(&taken_back.body), json!({ "action": "take_back", "id": id }));

    assert_eq!(shown.header("content-encoding"), "aes128gcm");
    assert_eq!((shown.header("urgency"), taken_back.header("urgency")), ("high", "low"));
    assert_eq!(shown.header("topic"), taken_back.header("topic"));

    hub.send(&address, id, &show(id)).await.unwrap();
    let again = server.received().pop().unwrap();
    assert_ne!(again.body, shown.body);
    let key = "idempotency-key";
    assert_eq!(again.header(key), shown.header(key), "a service can tell that it is the same");
    assert_ne!(taken_back.header(key), shown.header(key));
    let public = hub.public_key().unwrap();
    assert!(shown.header("authorization").ends_with(&format!(", k={public}")));
}

#[tokio::test]
async fn the_reply_decides_what_happens_next() {
    for (status, header, expected) in [
        (200, Some(("push-skipped", "too_many_silent".to_owned())), "skipped"),
        (404, None, "gone"),
        (410, None, "gone"),
        (429, Some(("retry-after", "120".to_owned())), "later 120000"),
        (503, Some(("retry-after", "Fri, 31 Dec 1999 23:59:59 GMT".to_owned())), "later"),
        (403, None, "refused"),
        (413, None, "refused"),
    ] {
        let server = Server::start(status, header).await;
        let found = match send(&server).await.unwrap_err() {
            Failure::Gone => "gone".to_owned(),
            Failure::Later { after_ms: Some(ms), .. } => format!("later {ms}"),
            Failure::Later { .. } => "later".into(),
            Failure::Skipped { .. } => "skipped".into(),
            Failure::Refused { .. } => "refused".into(),
        };
        assert_eq!(found, expected, "{status}");
    }
}

#[tokio::test]
async fn a_redirect_is_not_followed() {
    let other = Server::start(201, None).await;
    let server = Server::start(307, Some(("location", other.url.clone()))).await;
    assert!(matches!(send(&server).await, Err(Failure::Refused { .. })));
    assert_eq!(other.received().len(), 0);
}

#[tokio::test]
async fn a_service_that_is_off_is_tried_again_without_showing_the_address() {
    let (hub, id) = (hub(), NotificationId::generate());
    let address = Device::new().subscription("http://127.0.0.1:1/secret");
    let failure = hub.send(&hub.accept(address).unwrap().saved, id, &show(id)).await.unwrap_err();
    assert!(matches!(&failure, Failure::Later { message, .. } if !message.contains("secret")), "{failure:?}");
}

#[test]
fn a_wrong_subscription_is_refused() {
    let device = Device::new();
    let mut wrong_key = device.subscription("https://push.example/1");
    wrong_key["keys"]["p256dh"] = json!("AAAA");
    let not_encrypted = device.subscription("http://push.example/1");
    for address in [Value::Null, json!({ "endpoint": "https://push.example" }), wrong_key, not_encrypted] {
        assert_eq!(hub().accept(address).unwrap_err().code(), "invalid_address");
    }
}

#[tokio::test]
async fn somebody_else_can_send_it_later_and_only_the_device_can_read_it() {
    let (hub, device, id) = (hub(), Device::new(), NotificationId::generate());
    let address = hub.accept(device.subscription("https://push.example/1")).unwrap().saved;
    let prepared = hub.prepared(&address, id, &show(id)).unwrap().unwrap();
    assert_eq!(prepared.url, "https://push.example/1");
    assert!(prepared.authorization.starts_with("vapid "));
    let body = base64::Engine::decode(&base64::prelude::BASE64_STANDARD, &prepared.body).unwrap();
    assert!(!String::from_utf8_lossy(&body).contains("Which one?"));
    assert_eq!(device.decrypt(&body)["text"], "Which one?");

    let server = Server::start(201, None).await;
    hub.send(&hub.accept(device.subscription(&server.url)).unwrap().saved, id, &show(id)).await.unwrap();
    assert_eq!(server.received()[0].header("topic"), prepared.topic, "the hub can take it back");
}
