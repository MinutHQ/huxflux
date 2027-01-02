//! What Apple and Google have in common.

use std::time::Duration;

use huxflux_kernel::Result;
use reqwest::{Client, ClientBuilder, RequestBuilder, Response, header::RETRY_AFTER, redirect::Policy};
use serde::{Deserialize, Serialize};

/// All that anyone sees of a message that the phone can't decrypt.
pub(crate) const FALLBACK: &str = "Something needs you";
/// Where the app finds the encrypted message.
pub(crate) const FIELD: &str = "huxflux";
/// Shorter than a hub waits, so that the hub still gets the reason.
const LONGEST: Duration = Duration::from_secs(4);

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Platform {
    Apple,
    Google,
}

/// An app as its platform knows it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub(crate) struct AppId {
    pub(crate) platform: Platform,
    pub(crate) app: String,
    /// Whether it is a build for development. Only Apple keeps those apart.
    #[serde(default)]
    pub(crate) sandbox: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Urgency {
    /// The user hears it at once.
    High,
    /// The user sees it when it suits the phone.
    Normal,
    /// Nobody sees it. The app may clean up.
    Silent,
}

#[derive(Clone, Debug)]
pub(crate) struct Message {
    /// Still encrypted, as text.
    pub(crate) content: String,
    pub(crate) urgency: Urgency,
    /// Seconds to keep it for a phone that is off.
    pub(crate) keep_s: u32,
    /// A newer message with the same one replaces it.
    pub(crate) topic: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// The phone no longer has the app, or never had it. With the time if the platform says since when.
    Gone {
        reason: String,
        since_ms: Option<i64>,
    },
    Later {
        reason: String,
        after_s: u64,
    },
    /// It is the message.
    Final {
        reason: String,
    },
    /// The publisher has to do something, such as replace a key.
    Setup {
        reason: String,
    },
}

#[async_trait::async_trait]
pub(crate) trait Sender: Send + Sync {
    async fn send(&self, token: &str, message: &Message, now_s: i64) -> Result<(), Refusal>;
}

pub(crate) fn client() -> ClientBuilder {
    Client::builder().timeout(LONGEST).redirect(Policy::none()).user_agent("huxflux")
}

/// Never with the address of the request, because it can contain the phone's token.
pub(crate) async fn ask(request: RequestBuilder, who: &str) -> Result<Response, Refusal> {
    request.send().await.map_err(|error| {
        tracing::warn!("{who} can't be reached: {}", error.without_url());
        Refusal::Later { reason: format!("{who} can't be reached."), after_s: 30 }
    })
}

pub(crate) fn retry_after(response: &Response) -> Option<u64> {
    response.headers().get(RETRY_AFTER)?.to_str().ok()?.trim().parse().ok()
}
