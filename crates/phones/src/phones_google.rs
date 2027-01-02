//! Firebase Cloud Messaging, with its HTTP v1 API.

use huxflux_kernel::Result;
use reqwest::{Client, Response, StatusCode, header::AUTHORIZATION};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::Mutex;
use url::Url;

use crate::{
    phones_platform::{FIELD, Message, Refusal, Sender, Urgency, ask, client, retry_after},
    phones_signing::SigningKey,
};

const WHO: &str = "Google";
const MAY: &str = "https://www.googleapis.com/auth/firebase.messaging";
const RENEW_BEFORE_S: i64 = 5 * 60;
const AFTER_FAILURE_S: u64 = 60;

pub(crate) struct Google {
    client: Client,
    messages: Url,
    app: String,
    account: Account,
    key: SigningKey,
    /// Held while asking for a new one, so that many messages at once ask only once.
    token: Mutex<Option<Token>>,
}

/// From the file that Google gives for a service account.
#[derive(Deserialize)]
pub(crate) struct Account {
    pub(crate) project_id: String,
    pub(crate) client_email: String,
    pub(crate) private_key: String,
    pub(crate) token_uri: Url,
}

#[derive(Clone)]
struct Token {
    text: String,
    ends_at_s: i64,
}

#[derive(Deserialize)]
struct Granted {
    access_token: String,
    expires_in: i64,
}

impl Google {
    pub(crate) fn new(service: &Url, app: String, account: Account, key: SigningKey) -> anyhow::Result<Self> {
        let messages = service.join(&format!("/v1/projects/{}/messages:send", account.project_id))?;
        Ok(Self { client: client().build()?, messages, app, account, key, token: Mutex::default() })
    }

    async fn token(&self, now_s: i64, refused: Option<&str>) -> Result<String, Refusal> {
        let mut saved = self.token.lock().await;
        if let Some(token) = saved.as_ref()
            && refused != Some(token.text.as_str())
            && now_s < token.ends_at_s - RENEW_BEFORE_S
        {
            return Ok(token.text.clone());
        }
        let claims = json!({
            "iss": self.account.client_email, "scope": MAY, "aud": self.account.token_uri,
            "iat": now_s, "exp": now_s + 3600,
        });
        let setup = |reason: &str| Refusal::Setup { reason: reason.into() };
        let signed = self.key.sign(&json!({ "alg": "RS256", "typ": "JWT" }), &claims);
        let signed = signed.map_err(|_| setup("Signing for Google failed."))?;
        let body =
            format!("grant_type=urn%3Aietf%3Aparams%3Aoauth%3Agrant-type%3Ajwt-bearer&assertion={signed}");
        let request = self.client.post(self.account.token_uri.clone());
        let request = request.header("content-type", "application/x-www-form-urlencoded").body(body);
        let response = ask(request, WHO).await?;
        let status = response.status();
        if status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS {
            return Err(later(&response, format!("Google answered {status} to the sign-in.")));
        }
        let refused = || setup("Google refuses the key of the service account.");
        let granted: Granted = response.json().await.map_err(|_| refused())?;
        let token = Token { text: granted.access_token, ends_at_s: now_s + granted.expires_in };
        Ok(saved.insert(token).text.clone())
    }

    /// Always as data, because Google shows other messages itself and the app then can't decrypt them.
    fn body(&self, phone: &str, message: &Message) -> Value {
        let priority = if message.urgency == Urgency::High { "high" } else { "normal" };
        json!({ "message": {
            "token": phone,
            "data": { FIELD: message.content },
            "android": {
                "priority": priority,
                "ttl": format!("{}s", message.keep_s),
                "restricted_package_name": self.app,
            },
        }})
    }
}

#[async_trait::async_trait]
impl Sender for Google {
    async fn send(&self, phone: &str, message: &Message, now_s: i64) -> Result<(), Refusal> {
        let body = self.body(phone, message);
        let mut token = self.token(now_s, None).await?;
        let mut is_first = true;
        loop {
            let request = self.client.post(self.messages.clone());
            let request = request.header(AUTHORIZATION, format!("Bearer {token}")).json(&body);
            let response = ask(request, WHO).await?;
            if response.status().is_success() {
                return Ok(());
            }
            if response.status() == StatusCode::UNAUTHORIZED && is_first {
                is_first = false;
                token = self.token(now_s, Some(&token)).await?;
                continue;
            }
            return Err(judge(response).await);
        }
    }
}

fn later(response: &Response, reason: String) -> Refusal {
    Refusal::Later { reason, after_s: retry_after(response).unwrap_or(AFTER_FAILURE_S) }
}

async fn judge(response: Response) -> Refusal {
    let status = response.status();
    let answered = format!("Google answered {status}.");
    if status.is_server_error() || status == StatusCode::TOO_MANY_REQUESTS {
        return later(&response, answered);
    }
    let body: Value = response.json().await.unwrap_or_default();
    let details = body.pointer("/error/details").and_then(Value::as_array).cloned().unwrap_or_default();
    let code = details.iter().find_map(|detail| detail.get("errorCode")?.as_str());
    let says = |code: &str| format!("Google says {code}.");
    // The same code stands for a wrong token and for a wrong message.
    let is_token = details
        .iter()
        .filter_map(|detail| detail.get("fieldViolations")?.as_array())
        .flatten()
        .any(|violation| violation.get("field").and_then(Value::as_str) == Some("message.token"));
    match (status.as_u16(), code) {
        (_, Some(code @ ("UNREGISTERED" | "SENDER_ID_MISMATCH"))) => {
            Refusal::Gone { reason: says(code), since_ms: None }
        }
        (400, Some(code @ "INVALID_ARGUMENT")) if is_token => {
            Refusal::Gone { reason: says(code), since_ms: None }
        }
        (400, _) => Refusal::Final { reason: answered },
        // Also a 404 without a code: then it is the project that doesn't exist, and no phone is gone.
        _ => Refusal::Setup { reason: answered },
    }
}
