use std::time::Duration;

const FIRST: Duration = Duration::from_millis(100);
const LONGEST: Duration = Duration::from_secs(30);
/// What worked for this long is working again.
const STABLE: Duration = Duration::from_secs(10);

/// How long to wait before trying again: longer each time, and never in step with others.
#[derive(Debug, Default)]
pub(crate) struct Retry {
    failures: u32,
}

impl Retry {
    /// `worked` is how long the last try went well.
    pub(crate) fn after(&mut self, worked: Duration) -> Duration {
        if worked >= STABLE {
            self.failures = 0;
        }
        let longest = FIRST.saturating_mul(2_u32.saturating_pow(self.failures)).min(LONGEST);
        self.failures += 1;
        longest.mul_f64(0.5 + fastrand::f64() / 2.0)
    }

    /// For a failure that trying again soon doesn't solve.
    pub(crate) fn much_later(&mut self) -> Duration {
        self.failures = 20;
        self.after(Duration::ZERO)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_longer_each_time_up_to_a_limit() {
        let mut retry = Retry::default();
        for expected in [100, 200, 400, 800, 1600, 3200, 6400, 12_800, 25_600, 30_000, 30_000] {
            let expected = Duration::from_millis(expected);
            let wait = retry.after(Duration::ZERO);
            assert!(wait >= expected / 2 && wait <= expected, "{wait:?}, not about {expected:?}");
        }
        assert!((0..100).all(|_| retry.after(Duration::ZERO) <= LONGEST), "also after a long time");
    }

    #[test]
    fn starts_again_only_after_it_worked_for_a_while() {
        let mut retry = Retry::default();
        assert!(retry.much_later() >= LONGEST / 2);
        assert!(retry.after(STABLE / 2) >= LONGEST / 2);
        assert!(retry.after(STABLE) <= FIRST);
        assert!(retry.after(Duration::ZERO) >= FIRST, "and then gets longer");
    }
}
