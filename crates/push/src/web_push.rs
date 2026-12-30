use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use huxflux_kernel::{Error, NotificationId, Result, is_protected};
use huxflux_notifications::{Address, Content, Failure, Way};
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

    async fn deliver(&self, address: &Value, id: NotificationId, content: &Content) -> Result<(), Failure> {
        let refused = |error: Error| Failure::Refused { message: error.message().into() };
        let subscription = Subscription::deserialize(address).map_err(|error| refused(error.into()))?;
        let keys = subscription.device_keys().map_err(refused)?;
        let body = encrypt(&keys, content.to_json().as_bytes()).map_err(refused)?;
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
            .header("content-encoding", "aes128gcm")
            .header("content-type", "application/octet-stream")
            .body(body);
        send(request).await
    }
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
