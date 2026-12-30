//! Apple's push service, as "Sending notification requests to APNs" describes it.

use std::sync::{Mutex, PoisonError};

use huxflux_kernel::Result;
use reqwest::{
    Client, Response, StatusCode,
    header::{AUTHORIZATION, HeaderName},
};
use serde::Deserialize;
use serde_json::{Value, json};
use url::Url;

use crate::{
    phones_platform::{FALLBACK, FIELD, Message, Refusal, Sender, Urgency, ask, client},
    phones_signing::SigningKey,
};

const WHO: &str = "Apple";
/// Apple wants a new one at least every hour, and at most every 20 minutes.
const RENEW_AFTER_S: i64 = 45 * 60;
const RENEW_AT_MOST_EVERY_S: i64 = 20 * 60;
/// Apple's advice after a failure on its side.
const AFTER_FAILURE_S: u64 = 15 * 60;

pub(crate) struct Apple {
    /// One for each key, because Apple ties a connection to the key that is used first.
    client: Client,
    service: Url,
    app: String,
    key: SigningKey,
    key_id: String,
    team_id: String,
    token: Mutex<Option<Token>>,
}

#[derive(Clone)]
struct Token {
    text: String,
    made_at_s: i64,
}

#[derive(Default, Deserialize)]
struct Problem {
    #[serde(default)]
    reason: String,
    timestamp: Option<i64>,
}

impl Apple {
    pub(crate) fn new(
        service: Url,
        app: String,
        key: SigningKey,
        key_id: String,
        team_id: String,
    ) -> anyhow::Result<Self> {
        // Apple speaks nothing older.
        let client = client().http2_prior_knowledge().build()?;
        Ok(Self { client, service, app, key, key_id, team_id, token: Mutex::default() })
    }

    /// `refused` is a token that Apple calls too old. `None` if it is too early for another.
    fn token(&self, now_s: i64, refused: Option<&str>) -> Result<Option<String>> {
        let mut saved = self.token.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(token) = saved.as_ref() {
            let age = now_s - token.made_at_s;
            let is_refused = refused == Some(token.text.as_str());
            if is_refused && age < RENEW_AT_MOST_EVERY_S {
                return Ok(None);
            }
            if !is_refused && age < RENEW_AFTER_S {
                return Ok(Some(token.text.clone()));
            }
        }
        let header = json!({ "alg": "ES256", "kid": self.key_id });
        let text = self.key.sign(&header, &json!({ "iss": self.team_id, "iat": now_s }))?;
        *saved = Some(Token { text: text.clone(), made_at_s: now_s });
        Ok(Some(text))
    }

    async fn post(
        &self,
        phone: &str,
        message: &Message,
        token: &str,
        now_s: i64,
    ) -> Result<Response, Refusal> {
        let wrong = |_| Refusal::Final { reason: "The phone's token can't be used.".into() };
        let address = self.service.join(&format!("/3/device/{phone}")).map_err(wrong)?;
        let silent = message.urgency == Urgency::Silent;
        let ends_at = match (message.keep_s, silent) {
            // Apple keeps one message for each app. A silent one must not push out one that the user has to see.
            (0, _) | (_, true) => 0,
            (keep_s, false) => now_s + i64::from(keep_s),
        };
        let mut request = self
            .client
            .post(address)
            .header(AUTHORIZATION, format!("bearer {token}"))
            .header(name("apns-topic"), &self.app)
            .header(name("apns-push-type"), if silent { "background" } else { "alert" })
            .header(name("apns-priority"), if message.urgency == Urgency::High { "10" } else { "5" })
            .header(name("apns-expiration"), ends_at.to_string());
        if let Some(topic) = message.topic.as_ref().filter(|_| !silent) {
            request = request.header(name("apns-collapse-id"), topic);
        }
        ask(request.json(&payload(message)), WHO).await
    }
}

const fn name(name: &'static str) -> HeaderName {
    HeaderName::from_static(name)
}

fn payload(message: &Message) -> Value {
    let aps = if message.urgency == Urgency::Silent {
        json!({ "content-available": 1 })
    } else {
        // The app replaces the text before anybody sees it. So this is only for when that fails.
        json!({ "alert": { "body": FALLBACK }, "sound": "default", "mutable-content": 1 })
    };
    json!({ "aps": aps, FIELD: message.content })
}

#[async_trait::async_trait]
impl Sender for Apple {
    async fn send(&self, phone: &str, message: &Message, now_s: i64) -> Result<(), Refusal> {
        let broken = |_| Refusal::Setup { reason: "Signing for Apple failed.".into() };
        let setup = |reason: &str| Refusal::Setup { reason: format!("Apple says {reason}.") };
        let mut token = self.token(now_s, None).map_err(broken)?.unwrap_or_default();
        let mut is_first = true;
        loop {
            let response = self.post(phone, message, &token, now_s).await?;
            let status = response.status();
            if status.is_success() {
                return Ok(());
            }
            let problem: Problem = response.json().await.unwrap_or_default();
            if problem.reason == "ExpiredProviderToken" && is_first {
                is_first = false;
                if let Some(newer) = self.token(now_s, Some(&token)).map_err(broken)? {
                    token = newer;
                    continue;
                }
                return Err(setup(&problem.reason));
            }
            return Err(judge(status, &problem));
        }
    }
}

fn judge(status: StatusCode, problem: &Problem) -> Refusal {
    let known = problem.reason.len() < 64 && problem.reason.bytes().all(|b| b.is_ascii_alphanumeric());
    let reason = match problem.reason.as_str() {
        reason if known && !reason.is_empty() => format!("Apple says {reason}."),
        _ => format!("Apple answered {status}."),
    };
    match (status.as_u16(), problem.reason.as_str()) {
        (410, _) => Refusal::Gone { reason, since_ms: problem.timestamp },
        (_, "BadDeviceToken" | "DeviceTokenNotForTopic") => Refusal::Gone { reason, since_ms: None },
        (429, "TooManyRequests") => Refusal::Later { reason, after_s: 60 },
        (429 | 500.., _) => Refusal::Later { reason, after_s: AFTER_FAILURE_S },
        (403, _) | (400, "BadTopic" | "TopicDisallowed" | "MissingTopic") => Refusal::Setup { reason },
        (400, "IdleTimeout") => Refusal::Later { reason, after_s: 30 },
        _ => Refusal::Final { reason },
    }
}
