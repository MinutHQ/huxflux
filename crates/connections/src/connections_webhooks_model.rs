//! Webhooks of outside agents for events, as MCP Events describes them. Pure.

use aws_lc_rs::hmac::{HMAC_SHA256, Key, sign};
use base64::{Engine, prelude::BASE64_STANDARD};
use huxflux_kernel::{Error, FileHash, OutsideRequestId, Result};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::connections_events::Interest;

const HOUR_MS: u64 = 3_600_000;
/// If the client doesn't say how long.
const USUAL_LIFE_MS: u64 = HOUR_MS;
/// A client that forgets to unsubscribe is called for a day at most.
const LONGEST_LIFE_MS: u64 = 24 * HOUR_MS;
const SHORTEST_LIFE_MS: u64 = 5 * 60_000;
/// How long a replaced secret still signs, for receivers that don't know the new one yet.
const BOTH_SECRETS_MS: i64 = 3_600_000;
const MOST_LETTERS: usize = 2000;
const SECRET_START: &str = "whsec_";

/// Only the client makes it, so only its receiver can check it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Secret(String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(..)")
    }
}

impl From<Secret> for String {
    fn from(secret: Secret) -> Self {
        secret.0
    }
}

impl TryFrom<String> for Secret {
    type Error = Error;

    fn try_from(text: String) -> Result<Self> {
        let secret = Self(text);
        if (24..=64).contains(&secret.bytes().len()) {
            return Ok(secret);
        }
        Err(Error::invalid("invalid_secret", "A secret is `whsec_` and then 24 to 64 bytes in base64."))
    }
}

impl Secret {
    /// Empty if it is none.
    fn bytes(&self) -> Vec<u8> {
        let encoded = self.0.strip_prefix(SECRET_START);
        encoded.and_then(|encoded| BASE64_STANDARD.decode(encoded).ok()).unwrap_or_default()
    }

    fn sign(&self, id: &str, at_s: i64, body: &str) -> String {
        let key = Key::new(HMAC_SHA256, &self.bytes());
        let tag = sign(&key, format!("{id}.{at_s}.{body}").as_bytes());
        format!("v1,{}", BASE64_STANDARD.encode(tag))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Secrets {
    now: Secret,
    /// The one before, and until when it counts.
    before: Option<(Secret, i64)>,
}

impl Secrets {
    pub(crate) fn new(now: Secret) -> Self {
        Self { now, before: None }
    }

    #[must_use]
    pub(crate) fn replaced_by(self, new: Secret, now_ms: i64) -> Self {
        if self.now == new {
            return self;
        }
        Self { now: new, before: Some((self.now, now_ms.saturating_add(BOTH_SECRETS_MS))) }
    }

    /// For the header. A receiver accepts it if one of them is right.
    pub(crate) fn signatures(&self, id: &str, now_ms: i64, body: &str) -> String {
        let before = self.before.iter().filter(|(_, until_ms)| *until_ms > now_ms).map(|(secret, _)| secret);
        let all = std::iter::once(&self.now).chain(before);
        all.map(|secret| secret.sign(id, now_ms / 1000, body)).collect::<Vec<_>>().join(" ")
    }
}

/// How long the client wants to be called.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Lifetime {
    #[default]
    Usual,
    Forever,
    Ms(u64),
}

impl Lifetime {
    /// Never forever, so that what nobody wants anymore ends by itself.
    pub(crate) fn granted_ms(self) -> i64 {
        let wanted = match self {
            Self::Usual => USUAL_LIFE_MS,
            Self::Forever => LONGEST_LIFE_MS,
            Self::Ms(wanted) => wanted.clamp(SHORTEST_LIFE_MS, LONGEST_LIFE_MS),
        };
        i64::try_from(wanted).unwrap_or(i64::MAX)
    }
}

#[derive(Clone, Debug)]
pub struct NewWebhook {
    /// Of the event.
    pub name: String,
    pub request: Option<OutsideRequestId>,
    pub url: String,
    pub secret: Secret,
    /// Goes on after this event. Without it, from now on.
    pub cursor: Option<u64>,
    /// Older events are left out.
    pub max_age_ms: Option<u64>,
    pub lifetime: Lifetime,
}

#[derive(Clone, Debug)]
pub(crate) struct Webhook {
    pub(crate) id: String,
    pub(crate) interest: Interest,
    pub(crate) url: Url,
    pub(crate) secrets: Secrets,
    pub(crate) expires_at_ms: i64,
    pub(crate) delivery: Delivery,
}

/// How well the calls work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Delivery {
    /// `false` once the hub has given up, until the client asks again.
    pub is_active: bool,
    pub last_at_ms: Option<i64>,
    pub last_error: Option<String>,
    pub failed_since_ms: Option<i64>,
}

impl Delivery {
    pub(crate) const NEW: Self =
        Self { is_active: true, last_at_ms: None, last_error: None, failed_since_ms: None };
}

pub(crate) fn address(url: &str) -> Result<Url> {
    let wrong = |text| Error::invalid("invalid_callback", text);
    if url.len() > MOST_LETTERS {
        return Err(wrong("The address is too long."));
    }
    let url = Url::parse(url).map_err(|_| wrong("The address is not a URL."))?;
    if url.scheme() != "https" {
        return Err(wrong("The address has to start with https."));
    }
    Ok(url)
}

/// The same for the same subscription, so that asking twice doesn't add a second one.
pub(crate) fn webhook_id(interest: &Interest, url: &Url) -> String {
    let Interest { connection, name, request } = interest;
    let request = request.map(|id| id.to_string()).unwrap_or_default();
    let key = serde_json::json!([connection, url, name, request]).to_string();
    let hash: String = FileHash::of(key.as_bytes()).to_string().chars().take(32).collect();
    format!("sub_{hash}")
}

/// Something that the receiver has not accepted yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Message {
    pub(crate) id: String,
    /// The number of the event.
    pub(crate) seq: u64,
    /// Without the cursor, which depends on what else is on its way.
    pub(crate) body: String,
    pub(crate) added_at_ms: i64,
    pub(crate) failures: usize,
}

/// Everything up to here has arrived or was given up. So a client that goes on from here misses nothing.
pub(crate) fn safe_cursor(event: u64, first_waiting: Option<u64>) -> u64 {
    match first_waiting {
        Some(first) if first < event => first.saturating_sub(1),
        _ => event,
    }
}

#[cfg(test)]
mod tests {
    use huxflux_kernel::ConnectionId;

    use super::*;

    const OLD: &str = "whsec_MfKQ9r8GKYqrTwjUPD8ILPZIo2LaLaSw";
    const NEW: &str = "whsec_AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";

    fn secret(text: &str) -> Secret {
        Secret::try_from(text.to_owned()).unwrap()
    }

    /// From the tests of Standard Webhooks.
    #[test]
    fn it_signs_as_the_standard_says() {
        let (id, body) = ("msg_p5jXN8AQM9LWM0D4loKWxJek", r#"{"test": 2432232314}"#);
        let signature = Secrets::new(secret(OLD)).signatures(id, 1_614_265_330_999, body);
        assert_eq!(signature, "v1,g0hM9SsE+OTPJTGt/tmIKtSyZlE3uFJELVlNIOLJ1OE=");
    }

    #[test]
    fn a_replaced_secret_signs_for_an_hour() {
        let both = Secrets::new(secret(OLD)).replaced_by(secret(NEW), 0);
        let (old, new) = (secret(OLD).sign("m", 1, "{}"), secret(NEW).sign("m", 1, "{}"));
        assert_eq!(both.signatures("m", 1000, "{}"), format!("{new} {old}"));
        let later = BOTH_SECRETS_MS + 1000;
        assert_eq!(both.signatures("m", later, "{}").split(' ').count(), 1);
        let same = both.clone().replaced_by(secret(NEW), 5);
        assert_eq!(same, both, "refreshing with the same one takes the old one from nobody");
    }

    #[test]
    fn a_secret_is_long_enough_and_never_logged() {
        let of = |bytes: usize| format!("whsec_{}", BASE64_STANDARD.encode(vec![7; bytes]));
        assert!(Secret::try_from(of(24)).is_ok() && Secret::try_from(of(64)).is_ok());
        for wrong in [of(23), of(65), of(24).replace("whsec_", ""), "whsec_???".into(), String::new()] {
            assert_eq!(Secret::try_from(wrong).unwrap_err().code(), "invalid_secret");
        }
        assert_eq!(format!("{:?}", Secrets::new(secret(OLD)).now), "Secret(..)");
    }

    #[test]
    fn nobody_is_called_forever() {
        let minutes = |lifetime: Lifetime| lifetime.granted_ms() / 60_000;
        assert_eq!(minutes(Lifetime::Usual), 60);
        assert_eq!(minutes(Lifetime::Forever), 24 * 60);
        assert_eq!([1, 600_000, u64::MAX].map(|ms| minutes(Lifetime::Ms(ms))), [5, 10, 24 * 60]);
    }

    #[test]
    fn a_cursor_never_skips_what_is_still_on_its_way() {
        assert_eq!(safe_cursor(5, None), 5);
        assert_eq!(safe_cursor(5, Some(5)), 5, "the event itself");
        assert_eq!(safe_cursor(5, Some(3)), 2);
    }

    #[test]
    fn each_part_of_a_subscription_makes_it_another_one() {
        let interest = |name: &str, request| Interest {
            connection: ConnectionId::generate(),
            name: name.into(),
            request,
        };
        let (one, url) = (interest("a", None), address("https://a.dev/x").unwrap());
        let id = webhook_id(&one, &url);
        assert_eq!(id, webhook_id(&one.clone(), &address("https://A.dev:443/x").unwrap()));
        let others = [
            webhook_id(&Interest { name: "b".into(), ..one.clone() }, &url),
            webhook_id(&Interest { request: Some(OutsideRequestId::generate()), ..one.clone() }, &url),
            webhook_id(&Interest { connection: ConnectionId::generate(), ..one.clone() }, &url),
            webhook_id(&one, &address("https://a.dev/y").unwrap()),
        ];
        assert!(id.len() == 36 && !others.contains(&id));
        for wrong in ["http://localhost/x", "a.dev", &format!("https://a.dev/{}", "a".repeat(2000))] {
            assert_eq!(address(wrong).unwrap_err().code(), "invalid_callback");
        }
    }
}
