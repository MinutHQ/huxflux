use aws_lc_rs::hmac::{HMAC_SHA256, Key, sign};
use base64::{
    Engine,
    prelude::{BASE64_STANDARD, BASE64_URL_SAFE_NO_PAD},
};
use huxflux_kernel::{Error, NotificationId, Result, is_protected};
use huxflux_notifications::{Address, Content, Failure, Prepared, Way};
use jiff::Timestamp;
use reqwest::{Client, header::AUTHORIZATION};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use url::Url;

use crate::{
    push_encryption::{DeviceKeys, encrypt},
    push_sender::{client, invalid, send},
    push_vapid::HubKey,
};

/// A day. Later, the user has seen it in the app.
const KEEP_S: &str = "86400";

/// Web Push, as RFC 8030 says. Browsers have a service of their own, and phones that of the app's publisher.
pub struct WebPush {
    client: Client,
    key: HubKey,
}

/// What a browser calls a push subscription.
#[derive(Debug, Serialize, Deserialize)]
struct Subscription {
    endpoint: Url,
    keys: Keys,
}

#[derive(Debug, Serialize, Deserialize)]
struct Keys {
    p256dh: String,
    auth: String,
}

impl Subscription {
    fn device_keys(&self) -> Result<DeviceKeys> {
        let decode = |text: &str| BASE64_URL_SAFE_NO_PAD.decode(text.trim_end_matches('=')).ok();
        let keys = || {
            let public = decode(&self.keys.p256dh)?.try_into().ok()?;
            Some(DeviceKeys { public, auth: decode(&self.keys.auth)?.try_into().ok()? })
        };
        keys().ok_or_else(|| invalid("The keys of the subscription are wrong."))
    }
}

impl WebPush {
    pub fn new(key: HubKey) -> Result<Self> {
        Ok(Self { client: client()?, key })
    }

    fn sealed(&self, address: &Value, id: NotificationId, content: &Content) -> Result<Prepared> {
        let subscription = Subscription::deserialize(address)?;
        let (keys, text) = (subscription.device_keys()?, content.to_json());
        Ok(Prepared {
            authorization: self.key.authorize(&subscription.endpoint, Timestamp::now())?,
            topic: topic(id),
            key: same_each_time(&keys, &text),
            body: BASE64_STANDARD.encode(encrypt(&keys, text.as_bytes())?),
            url: subscription.endpoint.into(),
        })
    }

    async fn deliver(&self, address: &Value, id: NotificationId, content: &Content) -> Result<(), Failure> {
        let refused = |error: Error| Failure::Refused { message: error.message().into() };
        let subscription = Subscription::deserialize(address).map_err(|error| refused(error.into()))?;
        let keys = subscription.device_keys().map_err(refused)?;
        let text = content.to_json();
        let body = encrypt(&keys, text.as_bytes()).map_err(refused)?;
        let who = self.key.authorize(&subscription.endpoint, Timestamp::now()).map_err(refused)?;
        // A service for phones needs to know whether something is shown, and can't read the content.
        let urgency = if matches!(content, Content::Show { .. }) { "high" } else { "low" };
        let request = self
            .client
            .post(subscription.endpoint)
            .header(AUTHORIZATION, who)
            .header("ttl", KEEP_S)
            .header("urgency", urgency)
            // A newer message with this topic replaces one that still waits for the device.
            .header("topic", topic(id))
            .header("idempotency-key", same_each_time(&keys, &text))
            .header("content-encoding", "aes128gcm")
            .header("content-type", "application/octet-stream")
            .body(body);
        send(request).await
    }
}

/// The encrypted text differs with each try. With this, a service can still tell that it had the message already.
fn same_each_time(keys: &DeviceKeys, text: &str) -> String {
    // With a secret of the device, so that nobody can check a guess of the text.
    BASE64_URL_SAFE_NO_PAD.encode(sign(&Key::new(HMAC_SHA256, &keys.auth), text.as_bytes()))
}

/// At most 32 letters, so without the start of the ID.
fn topic(id: NotificationId) -> String {
    id.to_string().trim_start_matches("ntf_").to_owned()
}

#[async_trait::async_trait]
impl Way for WebPush {
    fn name(&self) -> &'static str {
        "web_push"
    }

    fn public_key(&self) -> Option<String> {
        Some(self.key.public())
    }

    fn is_for_apps(&self) -> bool {
        true
    }

    fn accept(&self, address: Value) -> Result<Address> {
        let subscription: Subscription = serde_json::from_value(address)
            .map_err(|_| invalid("Send the browser's push subscription as it is."))?;
        if !is_protected(&subscription.endpoint) {
            return Err(invalid("The address of a push service must start with https."));
        }
        subscription.device_keys()?.check()?;
        Ok(Address { saved: serde_json::to_value(subscription)?, secret: None })
    }

    fn prepared(&self, address: &Value, id: NotificationId, content: &Content) -> Result<Option<Prepared>> {
        self.sealed(address, id, content).map(Some)
    }

    async fn send(&self, address: &Value, id: NotificationId, content: &Content) -> Result<(), Failure> {
        self.deliver(address, id, content).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_topic_is_as_short_as_the_standard_asks() {
        assert_eq!(topic(NotificationId::generate()).len(), 32);
    }
}
