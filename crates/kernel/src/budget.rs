//! How much of a service's limit the hub may use, and how long it waits after a failure.

use serde::{Deserialize, Serialize};

const MINUTE_MS: i64 = 60 * 1000;
/// The part of a limit that reading in the background may use. The user's other tools need the rest.
const SHARE: u32 = 5;

/// What a request cost, and how much is left of the limit it counts against.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub struct Used {
    pub cost: u32,
    pub size: u32,
    pub remaining: u32,
    pub resets_at_ms: i64,
}

/// Twice as long each time, up to `longest_ms`.
pub fn wait_after(failures: u32, first_ms: i64, longest_ms: i64) -> i64 {
    first_ms.saturating_mul(1 << failures.saturating_sub(1).min(20)).min(longest_ms)
}

/// How much of a limit was used, by the hub and by everyone else with the same sign-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limit {
    pub size: u32,
    pub remaining: u32,
    pub resets_at_ms: i64,
    /// By reading in the background, since the last reset.
    pub own: u32,
    pub last_at_ms: i64,
}

impl Limit {
    pub fn after(before: Option<Self>, used: Used, is_background: bool, now_ms: i64) -> Self {
        // Some hosts move the reset by a second between answers.
        let same = before.filter(|limit| {
            now_ms < limit.resets_at_ms && (limit.resets_at_ms - used.resets_at_ms).abs() < MINUTE_MS
        });
        let cost = if is_background { used.cost } else { 0 };
        Self {
            size: used.size,
            remaining: used.remaining,
            resets_at_ms: used.resets_at_ms,
            own: same.map_or(0, |limit| limit.own).saturating_add(cost),
            last_at_ms: now_ms,
        }
    }

    /// When the next request in the background may be sent. Can be in the past.
    pub fn free_at_ms(&self, now_ms: i64) -> i64 {
        if now_ms >= self.resets_at_ms {
            return now_ms;
        }
        let share = self.size / SHARE;
        let left = share.saturating_sub(self.own).min(self.remaining / 2);
        if left == 0 {
            return self.resets_at_ms;
        }
        if left > share / 2 {
            return now_ms;
        }
        // Spread, so that news doesn't stop for the rest of the hour.
        self.last_at_ms + (self.resets_at_ms - self.last_at_ms) / i64::from(left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: i64 = 1000;
    const M: i64 = MINUTE_MS;
    const HOUR_MS: i64 = 60 * M;

    fn limit(remaining: u32, own: u32) -> Limit {
        Limit { size: 5000, remaining, resets_at_ms: HOUR_MS, own, last_at_ms: 0 }
    }

    #[test]
    fn the_background_keeps_to_its_share() {
        assert_eq!(limit(5000, 0).free_at_ms(S), S);
        assert_eq!(limit(4000, 1000).free_at_ms(S), HOUR_MS, "its share is used up");
        assert_eq!(limit(4250, 750).free_at_ms(S), HOUR_MS / 250, "spread over the hour");
        assert_eq!(limit(1, 0).free_at_ms(S), HOUR_MS, "others used the rest");
        assert_eq!(limit(200, 0).free_at_ms(S), HOUR_MS / 100, "little is left");
        assert_eq!(limit(0, 5000).free_at_ms(HOUR_MS), HOUR_MS, "the limit is new again");
    }

    #[test]
    fn only_the_background_counts_towards_its_share_and_only_until_the_reset() {
        let used = |resets_at_ms| Used { cost: 2, size: 5000, remaining: 10, resets_at_ms };
        let first = Limit::after(None, used(HOUR_MS), true, 1);
        let second = Limit::after(Some(first), used(HOUR_MS + S), true, 2);
        assert_eq!((first.own, second.own), (2, 4));
        assert_eq!(Limit::after(Some(second), used(HOUR_MS), false, 3).own, 4);
        assert_eq!(Limit::after(Some(second), used(2 * HOUR_MS), true, 3).own, 2);
    }

    #[test]
    fn a_limit_for_each_minute_starts_again_with_the_minute() {
        let used = |resets_at_ms| Used { cost: 20, size: 100, remaining: 80, resets_at_ms };
        let first = Limit::after(None, used(M), true, S);
        assert_eq!(first.free_at_ms(2 * S), M);
        // The next one can seem to be a bit shorter, because hosts round.
        assert_eq!(Limit::after(Some(first), used(2 * M - S), true, M + S).own, 20);
    }

    #[test]
    fn waiting_gets_longer_up_to_a_limit() {
        let waits = [1, 2, 3, 40].map(|failures| wait_after(failures, 5 * S, M));
        assert_eq!(waits, [5 * S, 10 * S, 20 * S, M]);
    }
}
