//! How trackers send requests, so that each handles a slow, broken or strange answer the same way.

use std::time::Duration;

use huxflux_kernel::{Error, Result};
use huxflux_store::Clock;
use reqwest::{Client, RequestBuilder, StatusCode, header::HeaderMap, redirect::Policy};
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::trackers_tracker::{TrackerError, TrackerErrorKind};

const LONGEST: Duration = Duration::from_secs(20);
const MOST_BYTES: usize = 16 * 1024 * 1024;

pub struct Wire {
    pub client: Client,
    clock: Clock,
}

/// Any answer, also one that says no.
#[derive(Clone, Debug)]
pub struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    /// `null` if it isn't JSON.
    pub body: Value,
}

impl Wire {
    pub fn new(clock: Clock) -> Result<Self> {
        Self::with_longest(clock, LONGEST)
    }

    /// For tests with a tracker that never answers.
    pub fn with_longest(clock: Clock, longest: Duration) -> Result<Self> {
        // A redirect would take the key to an address that the user didn't choose.
        let client = Client::builder().timeout(longest).redirect(Policy::none()).user_agent("huxflux");
        Ok(Self { client: client.build().map_err(Error::internal)?, clock })
    }

    pub async fn send(&self, request: RequestBuilder) -> Result<Reply, TrackerError> {
        let mut response = request.send().await.map_err(unreachable)?;
        let (status, headers) = (response.status(), response.headers().clone());
        let mut bytes = Vec::new();
        while let Some(part) = response.chunk().await.map_err(unreachable)? {
            bytes.extend_from_slice(&part);
            if bytes.len() > MOST_BYTES {
                return Err(unavailable("The issue tracker's answer is too long.".into()));
            }
        }
        Ok(Reply { status, headers, body: serde_json::from_slice(&bytes).unwrap_or_default() })
    }

    /// The usual meaning of a status. `why` is what the tracker says itself.
    pub fn check(&self, reply: &Reply, why: Option<&str>) -> Result<(), TrackerError> {
        let kind = match reply.status {
            status if status.is_success() => return Ok(()),
            StatusCode::UNAUTHORIZED => TrackerErrorKind::NotSignedIn,
            StatusCode::FORBIDDEN => TrackerErrorKind::NotAllowed,
            StatusCode::NOT_FOUND | StatusCode::GONE => TrackerErrorKind::NotFound,
            StatusCode::TOO_MANY_REQUESTS => TrackerErrorKind::RateLimited { until_ms: self.retry_at(reply) },
            status if status.is_client_error() && status != StatusCode::REQUEST_TIMEOUT => {
                TrackerErrorKind::Refused
            }
            _ => TrackerErrorKind::Unavailable,
        };
        Err(TrackerError { kind, message: message(kind, reply.status, why) })
    }

    fn retry_at(&self, reply: &Reply) -> Option<i64> {
        let seconds: i64 = reply.headers.get("retry-after")?.to_str().ok()?.trim().parse().ok()?;
        Some(self.clock.now().as_millisecond().saturating_add(seconds.max(0).saturating_mul(1000)))
    }
}

impl Reply {
    pub fn read<T: DeserializeOwned>(self) -> Result<T, TrackerError> {
        // Without the details, which could repeat what is in the answer.
        serde_json::from_value(self.body)
            .map_err(|_| unavailable("The issue tracker answered in another form than expected.".into()))
    }

    pub fn number(&self, header: &str) -> Option<i64> {
        self.headers.get(header)?.to_str().ok()?.trim().parse().ok()
    }
}

fn message(kind: TrackerErrorKind, status: StatusCode, why: Option<&str>) -> String {
    let text = match kind {
        TrackerErrorKind::NotSignedIn => "The issue tracker refused the key.",
        TrackerErrorKind::NotAllowed => "The account may not do this in the issue tracker.",
        TrackerErrorKind::NotFound => "The issue tracker doesn't have this, or the account can't see it.",
        TrackerErrorKind::RateLimited { .. } => "The limit of the issue tracker is reached for now.",
        TrackerErrorKind::Refused => "The issue tracker refused the request.",
        TrackerErrorKind::Unavailable => return format!("The issue tracker answered {status}."),
    };
    match why.map(|why| why.chars().take(300).collect::<String>()) {
        Some(why) => format!("{text} It says: {why}"),
        None => text.into(),
    }
}

fn unavailable(message: String) -> TrackerError {
    TrackerError { kind: TrackerErrorKind::Unavailable, message }
}

/// Without the address, which can have a password in it.
fn unreachable(error: reqwest::Error) -> TrackerError {
    if error.is_timeout() {
        return unavailable("The issue tracker took too long to answer.".into());
    }
    unavailable(format!("The issue tracker can't be reached: {}", error.without_url()))
}
