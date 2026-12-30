//! When to start a plugin again, and when to give up. Pure.

use std::{collections::VecDeque, time::Duration};

use huxflux_kernel::Retry;

const PERIOD: Duration = Duration::from_mins(10);

#[derive(Debug)]
pub(crate) struct Crashes {
    /// More than this within `PERIOD` are too many.
    allowed: usize,
    /// When it failed, counted from the first start.
    at: VecDeque<Duration>,
    retry: Retry,
}

impl Crashes {
    pub(crate) fn new(allowed: usize) -> Self {
        Self { allowed, at: VecDeque::new(), retry: Retry::default() }
    }

    /// How long to wait before the next start, or `None` to give up. `worked` is how long it ran this time.
    pub(crate) fn after(&mut self, now: Duration, worked: Duration) -> Option<Duration> {
        self.at.push_back(now);
        self.at.retain(|at| now.saturating_sub(*at) < PERIOD);
        (self.at.len() <= self.allowed).then(|| self.retry.after(worked))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn seconds(seconds: u64) -> Duration {
        Duration::from_secs(seconds)
    }

    #[test]
    fn it_waits_longer_each_time_and_then_gives_up() {
        let mut crashes = Crashes::new(5);
        let waits: Vec<_> = (0..5).map(|n| crashes.after(seconds(n), Duration::ZERO).unwrap()).collect();
        assert!(waits[4] > waits[0] * 4, "{waits:?}");
        assert_eq!(crashes.after(seconds(5), Duration::ZERO), None);
    }

    #[test]
    fn one_that_fails_now_and_then_goes_on_and_one_that_works_only_for_a_while_does_not() {
        let mut rare = Crashes::new(5);
        assert!((1..50).all(|n| rare.after(seconds(n * 300), seconds(300)).is_some()));
        let mut often = Crashes::new(5);
        assert!((1..50).any(|n| often.after(seconds(n * 60), seconds(60)).is_none()));
    }
}
