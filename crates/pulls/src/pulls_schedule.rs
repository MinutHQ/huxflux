//! When to ask a code host again, and how much of its limit that may use.

use crate::pulls_host::Used;

pub(crate) const SECOND_MS: i64 = 1000;
pub(crate) const MINUTE_MS: i64 = 60 * SECOND_MS;
pub(crate) const HOUR_MS: i64 = 60 * MINUTE_MS;
const DAY_MS: i64 = 24 * HOUR_MS;

/// After publishing. Most pull requests are opened within seconds of it.
const FOLLOW_UPS_MS: [i64; 5] = [0, 5 * SECOND_MS, 15 * SECOND_MS, 45 * SECOND_MS, 2 * MINUTE_MS];
/// Work that has no pull request by then will probably never get one.
const GIVE_UP_MS: i64 = 7 * DAY_MS;
/// The part of a limit that reading in the background may use. The user's other tools need the rest.
const SHARE: u32 = 5;

/// What is going on in one repository. All times are in milliseconds.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Situation {
    pub(crate) read: i64,
    pub(crate) published: Option<i64>,
    /// When work was last published that has no pull request yet.
    pub(crate) waiting_since: Option<i64>,
    /// When the newest commit with running checks was first seen.
    pub(crate) checks_since: Option<i64>,
    /// When something last happened to a pull request that is open.
    pub(crate) active: Option<i64>,
}

/// `None` if nothing is left to wait for.
pub(crate) fn next_read(now: &Situation) -> Option<i64> {
    let read = now.read;
    let follow_up = now
        .published
        .and_then(|published| FOLLOW_UPS_MS.into_iter().map(|after| published + after).find(|at| *at > read));
    let every = |steps: [(i64, i64); 2], last, since| {
        let step = steps.into_iter().find(|(until, _)| read - since < *until);
        read + step.map_or(last, |(_, wait)| wait)
    };
    let steps = [(10 * MINUTE_MS, 30 * SECOND_MS), (30 * MINUTE_MS, MINUTE_MS)];
    let checks = now.checks_since.map(|since| every(steps, 3 * MINUTE_MS, since));
    let waiting = now.waiting_since.filter(|since| read - since < GIVE_UP_MS);
    let steps = [(HOUR_MS, 3 * MINUTE_MS), (DAY_MS, 10 * MINUTE_MS)];
    let quiet = now.active.max(waiting).map(|active| every(steps, 30 * MINUTE_MS, active));
    [follow_up, checks, quiet].into_iter().flatten().min()
}

/// Twice as long each time, up to `longest_ms`.
pub(crate) fn wait_after(failures: u32, first_ms: i64, longest_ms: i64) -> i64 {
    first_ms.saturating_mul(1 << failures.saturating_sub(1).min(20)).min(longest_ms)
}

/// How much of a limit was used, by the hub and by everyone else with the same sign-in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Limit {
    pub(crate) size: u32,
    pub(crate) remaining: u32,
    pub(crate) resets_at_ms: i64,
    /// By reading in the background, since the last reset.
    pub(crate) own: u32,
    pub(crate) last_at_ms: i64,
}

impl Limit {
    pub(crate) fn after(before: Option<Self>, used: Used, is_background: bool, now_ms: i64) -> Self {
        // Some hosts move the reset by a second between answers.
        let same = before.filter(|limit| (limit.resets_at_ms - used.resets_at_ms).abs() < MINUTE_MS);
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
    pub(crate) fn free_at_ms(&self, now_ms: i64) -> i64 {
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

    const S: i64 = SECOND_MS;
    const M: i64 = MINUTE_MS;

    fn at(read: i64) -> Situation {
        Situation { read, ..Situation::default() }
    }

    #[test]
    fn work_that_was_just_published_is_followed_closely_and_then_less() {
        let mut now = 0;
        let mut reads = Vec::new();
        for _ in 0..7 {
            let published = Some(1);
            let situation = Situation { published, waiting_since: published, ..at(now) };
            now = next_read(&situation).unwrap();
            reads.push(now - 1);
        }
        assert_eq!(reads, [0, 5 * S, 15 * S, 45 * S, 2 * M, 5 * M, 8 * M]);
    }

    #[test]
    fn it_ends_when_nothing_is_left() {
        assert_eq!(next_read(&Situation { published: Some(0), ..at(10 * M) }), None);
        let waiting = |days: i64| {
            let read = days * DAY_MS;
            next_read(&Situation { waiting_since: Some(0), ..at(read) }).map(|next| next - read)
        };
        assert_eq!((waiting(6), waiting(8)), (Some(30 * M), None));
    }

    #[test]
    fn running_checks_are_read_often_at_first_and_quiet_ones_rarely() {
        let after = |minutes: i64, checks: bool| {
            let since = Some(0);
            let checks_since = since.filter(|_| checks);
            let read = minutes * M;
            let situation = Situation { checks_since, active: since, ..at(read) };
            next_read(&situation).unwrap() - read
        };
        assert_eq!([after(1, true), after(20, true), after(50, true)], [30 * S, M, 3 * M]);
        assert_eq!([after(1, false), after(300, false), after(3000, false)], [3 * M, 10 * M, 30 * M]);
    }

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
    fn waiting_gets_longer_up_to_a_limit() {
        let waits = [1, 2, 3, 40].map(|failures| wait_after(failures, 5 * S, M));
        assert_eq!(waits, [5 * S, 10 * S, 20 * S, M]);
    }
}
