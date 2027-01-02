use aws_lc_rs::hmac::{HMAC_SHA256, Key, sign};
use base64::{Engine, prelude::BASE64_STANDARD};
use huxflux_kernel::{NotificationId, Result, random};
use huxflux_notifications::{Address, Content, Failure, Way};
use jiff::Timestamp;
use reqwest::{Client, header::CONTENT_TYPE};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use crate::push_sender::{client, invalid, send};

const SECRET_START: &str = "whsec_";

/// Sends the content as JSON, signed as [Standard Webhooks](https://www.standardwebhooks.com) says.
pub struct Webhook {
    client: Client,
}

#[derive(Debug, Serialize, Deserialize)]
struct Saved {
    url: Url,
    /// In base64.
    secret: String,
}

impl Webhook {
    pub fn new() -> Result<Self> {
        Ok(Self { client: client()? })
    }
}

/// `None` if the secret is damaged.
fn signature(secret: &str, id: &str, at_s: i64, body: &str) -> Option<String> {
    let key = Key::new(HMAC_SHA256, &BASE64_STANDARD.decode(secret).ok()?);
    let tag = sign(&key, format!("{id}.{at_s}.{body}").as_bytes());
    Some(format!("v1,{}", BASE64_STANDARD.encode(tag)))
}

#[async_trait::async_trait]
impl Way for Webhook {
    fn name(&self) -> &'static str {
        "webhook"
    }

    fn is_for_apps(&self) -> bool {
        false
    }

    fn accept(&self, address: Value) -> Result<Address> {
        let url = address.get("url").and_then(Value::as_str).and_then(|url| Url::parse(url).ok());
        // Also without encryption, because it can be another computer in the user's own network.
        let url = url.filter(|url| matches!(url.scheme(), "http" | "https"));
        let url = url.ok_or_else(|| invalid("A webhook needs a `url` that starts with http or https."))?;
        let secret = BASE64_STANDARD.encode(random::<32>()?);
        let shown = Some(format!("{SECRET_START}{secret}"));
        Ok(Address { saved: serde_json::to_value(Saved { url, secret })?, secret: shown })
    }

    async fn send(&self, address: &Value, id: NotificationId, content: &Content) -> Result<(), Failure> {
        let damaged = || Failure::Refused { message: "The saved address is damaged.".into() };
        let Saved { url, secret } = Saved::deserialize(address).map_err(|_| damaged())?;
        // Showing and taking back are two messages, and receivers skip an ID that they know.
        let id = match content {
            Content::Show { .. } => id.to_string(),
            Content::TakeBack { .. } => format!("{id}:taken_back"),
        };
        let (at_s, body) = (Timestamp::now().as_second(), content.to_json());
        let signature = signature(&secret, &id, at_s, &body).ok_or_else(damaged)?;
        let request = self
            .client
            .post(url)
            .header(CONTENT_TYPE, "application/json")
            .header("webhook-id", id)
            .header("webhook-timestamp", at_s)
            .header("webhook-signature", signature)
            .body(body);
        send(request).await
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    /// The example of the standard.
    #[test]
    fn it_signs_as_the_standard_does() {
        let secret = "MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw";
        let signed =
            signature(secret, "msg_p5jXN8AQM9LWM0D4loKWxJek", 1_614_265_330, r#"{"test": 2432232314}"#);
        assert_eq!(signed.as_deref(), Some("v1,g0hM9SsE+OTPJTGt/tmIKtSyZlE3uFJELVlNIOLJ1OE="));
    }

    #[test]
    fn a_webhook_needs_an_address_and_gets_a_secret() {
        let webhook = Webhook::new().unwrap();
        for address in [json!({}), json!({ "url": "mailto:me@example.com" }), json!("https://example.com")] {
            assert_eq!(webhook.accept(address).unwrap_err().code(), "invalid_address");
        }
        let accept = || webhook.accept(json!({ "url": "http://nas.local/hook" })).unwrap().secret;
        assert!(accept().unwrap().starts_with(SECRET_START));
        assert_ne!(accept(), accept());
    }
}
