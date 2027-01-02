use base64::{Engine, prelude::BASE64_STANDARD};
use huxflux_kernel::NotificationId;
use huxflux_notifications::{Content, Failure, Way};
use huxflux_push::Email;
use serde_json::{Value, json};

use crate::mail_server::{Kind, MailServer};

const FINE: &str = "235 welcome";

fn address(email: &Email, server: &MailServer, security: &str) -> Value {
    let address = json!({
        "host": "localhost", "port": server.port, "security": security, "user": "me@example.com",
        "password": "planted", "to": "You <you@example.com>",
    });
    email.accept(address).unwrap().saved
}

fn show(id: NotificationId) -> Content {
    let (title, text) = ("Huxflux crashed\r\nBcc: other@example.com".into(), "On desk, 1 Jan, 14:05.".into());
    Content::Show { id, title, text, count: 1, notices: vec![] }
}

#[tokio::test]
async fn an_email_arrives_encrypted_either_way() {
    for (kind, security) in [(Kind::Encrypted, "tls"), (Kind::AsksFirst, "starttls")] {
        let server = MailServer::start(kind, FINE).await;
        let email = Email::new(&[&server.certificate]).unwrap();
        let (address, id) = (address(&email, &server, security), NotificationId::generate());
        email.send(&address, id, &show(id)).await.unwrap();
        let heard = server.heard();
        let login = BASE64_STANDARD.encode("\0me@example.com\0planted");
        for expected in [
            format!("AUTH PLAIN {login}"),
            "MAIL FROM:<me@example.com>".into(),
            "RCPT TO:<you@example.com>".into(),
            format!("Message-ID: <{id}@huxflux.invalid>"),
            "On desk, 1 Jan, 14:05.".into(),
        ] {
            assert!(heard.contains(&expected), "{expected} is missing: {heard}");
        }
        assert!(heard.contains("Subject: Huxflux crashed"), "{heard}");
        assert!(!heard.contains("\nBcc:"), "a title can't add a recipient: {heard}");

        let before = server.heard();
        email.send(&address, id, &Content::TakeBack { id }).await.unwrap();
        assert_eq!(server.heard(), before, "an email can't be taken back");
    }
}

#[tokio::test]
async fn the_password_never_goes_to_a_server_that_nobody_checked() {
    let id = NotificationId::generate();
    let server = MailServer::start(Kind::CannotEncrypt, FINE).await;
    let email = Email::new(&[&server.certificate]).unwrap();
    email.send(&address(&email, &server, "starttls"), id, &show(id)).await.unwrap_err();
    assert!(!server.heard().contains("AUTH"), "{}", server.heard());

    let stranger = MailServer::start(Kind::Encrypted, FINE).await;
    let email = Email::new(&[]).unwrap();
    email.send(&address(&email, &stranger, "tls"), id, &show(id)).await.unwrap_err();
    assert_eq!(stranger.heard(), "");
}

#[tokio::test]
async fn a_wrong_password_is_told_and_a_busy_server_is_tried_again() {
    let id = NotificationId::generate();
    for (answer, is_final) in [("535 wrong password", true), ("454 busy", false)] {
        let server = MailServer::start(Kind::Encrypted, answer).await;
        let email = Email::new(&[&server.certificate]).unwrap();
        let failure = email.send(&address(&email, &server, "tls"), id, &show(id)).await.unwrap_err();
        let (Failure::Refused { message } | Failure::Later { message, .. }) = &failure else {
            panic!("{failure:?}")
        };
        assert_eq!(matches!(failure, Failure::Refused { .. }), is_final, "{failure:?}");
        assert!(message.contains(answer.get(..3).unwrap()) && !message.contains("planted"), "{message}");
    }
}
