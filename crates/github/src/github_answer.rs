//! What an answer cost, and what an error means.

use huxflux_kernel::Used;
use huxflux_pulls::{HostError, HostErrorKind};
use jiff::Timestamp;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::Value;

use crate::{github_connection::Reply, github_program::unavailable};

const LONGEST_MESSAGE: usize = 300;

#[derive(Deserialize)]
struct Problem {
    #[serde(default)]
    message: String,
    /// What exactly, where the message only says that something is wrong.
    #[serde(default)]
    errors: Vec<Value>,
}

impl Problem {
    fn text(self) -> String {
        let details = self.errors.iter().filter_map(|error| error["message"].as_str());
        std::iter::once(self.message.as_str()).chain(details).collect::<Vec<_>>().join(". ")
    }
}

/// `None` if this GitHub has no limits, as some companies choose for their own.
pub(crate) fn used(reply: &Reply, cost: u32) -> Option<Used> {
    let number = |name| u32::try_from(reply.number(name)?).ok();
    Some(Used {
        // An unchanged answer is free.
        cost: if reply.status == 304 { 0 } else { cost },
        size: number("x-ratelimit-limit")?,
        remaining: number("x-ratelimit-remaining")?,
        resets_at_ms: reply.number("x-ratelimit-reset")?.checked_mul(1000)?,
    })
}

/// The cost of several requests for one answer.
pub(crate) fn together(before: Option<Used>, last: Option<Used>) -> Option<Used> {
    let (Some(before), Some(last)) = (before, last) else { return last.or(before) };
    Some(Used { cost: before.cost + last.cost, ..last })
}

pub(crate) fn read<T: DeserializeOwned>(body: &[u8]) -> Result<T, HostError> {
    serde_json::from_slice(body).map_err(|error| {
        tracing::warn!("an answer of GitHub was not understood: {error}");
        unavailable("GitHub sent an answer that Huxflux doesn't understand.")
    })
}

/// `None` if it isn't an error.
pub(crate) fn error(reply: &Reply, now: Timestamp) -> Option<HostError> {
    if reply.status < 400 {
        return None;
    }
    let said = serde_json::from_slice(&reply.body).map(Problem::text);
    let said: String = said.unwrap_or_default().chars().take(LONGEST_MESSAGE).collect();
    let is_limit = matches!(reply.status, 403 | 429)
        && (reply.status == 429
            || reply.header("retry-after").is_some()
            || reply.number("x-ratelimit-remaining") == Some(0)
            || said.to_lowercase().contains("rate limit"));
    if is_limit {
        return Some(limited(reply, now));
    }
    let (kind, explanation) = match reply.status {
        401 => (HostErrorKind::NotSignedIn, "GitHub no longer accepts the sign-in. Run `gh auth login`."),
        403 => (HostErrorKind::NotAllowed, "GitHub doesn't allow this."),
        404 | 410 | 451 => {
            (HostErrorKind::NotFound, "GitHub doesn't have this, or your account may not see it.")
        }
        500.. => (HostErrorKind::Unavailable, "GitHub has a problem."),
        _ => (HostErrorKind::Unsupported, "GitHub refused the request."),
    };
    let message = if said.is_empty() { explanation.into() } else { format!("{explanation} It says: {said}") };
    Some(HostError { kind, message })
}

pub(crate) fn limited(reply: &Reply, now: Timestamp) -> HostError {
    let after =
        reply.number("retry-after").map(|seconds| now.as_millisecond() + seconds.saturating_mul(1000));
    let is_used_up = reply.number("x-ratelimit-remaining") == Some(0);
    let reset = reply.number("x-ratelimit-reset").filter(|_| is_used_up).map(|at| at.saturating_mul(1000));
    let kind = HostErrorKind::RateLimited { until_ms: after.or(reset) };
    HostError { kind, message: "GitHub asked to wait before the next request.".into() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind(status: u16, headers: &[(&str, &str)], message: &str) -> HostErrorKind {
        let headers = headers.iter().map(|(name, value)| ((*name).into(), (*value).into())).collect();
        let body = serde_json::json!({ "message": message }).to_string().into_bytes();
        error(&Reply { status, headers, body }, Timestamp::from_second(1000).unwrap()).unwrap().kind
    }

    #[test]
    fn waiting_is_told_apart_from_not_allowed() {
        let until = |until_ms| HostErrorKind::RateLimited { until_ms };
        assert_eq!(kind(403, &[], "Resource not accessible"), HostErrorKind::NotAllowed);
        let left = ("x-ratelimit-remaining", "10");
        assert_eq!(kind(403, &[left], "You have exceeded a secondary rate limit"), until(None));
        assert_eq!(kind(403, &[left, ("retry-after", "60")], ""), until(Some(1_060_000)));
        let none_left = [("x-ratelimit-remaining", "0"), ("x-ratelimit-reset", "2000")];
        assert_eq!(kind(403, &none_left, ""), until(Some(2_000_000)));
        assert_eq!(kind(429, &[left, ("x-ratelimit-reset", "2000")], ""), until(None));
    }

    #[test]
    fn other_errors_have_a_kind() {
        assert_eq!(kind(401, &[], ""), HostErrorKind::NotSignedIn);
        assert_eq!(kind(404, &[], ""), HostErrorKind::NotFound);
        assert_eq!(kind(422, &[], ""), HostErrorKind::Unsupported);
        assert_eq!(kind(502, &[], "rate limit"), HostErrorKind::Unavailable);
    }
}
