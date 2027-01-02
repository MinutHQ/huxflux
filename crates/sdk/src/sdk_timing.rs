use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// How patient the SDK is. Only tests need others than the usual ones.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    /// The hub says something at least every 15 seconds. After this long without anything, the connection is dead.
    pub silence: Duration,
    /// Until a short answer begins.
    pub answer: Duration,
    /// The same for what an app asks. Some machines have to download or to look for something first.
    pub long_answer: Duration,
    /// For the hub at home, before the relay is tried.
    pub home: Duration,
    /// After the first failed try. Later ones wait up to `longest_wait`.
    pub first_wait: Duration,
    pub longest_wait: Duration,
    /// After being away for longer than this, everything is loaded again. It is faster than hearing what was missed.
    pub resume_within: Duration,
    /// Events that come in this time cause one request.
    pub together: Duration,
    /// An app gets at most one update of the same data in this time.
    pub between_updates: Duration,
    /// How much of the local copy can be lost if the app is killed.
    pub save: Duration,
    /// The hub knows a command again for a day. Later, the same one could be carried out a second time.
    pub remembered: Duration,
}

impl Default for Timing {
    fn default() -> Self {
        Self {
            silence: Duration::from_secs(30),
            answer: Duration::from_mins(1),
            long_answer: Duration::from_secs(150),
            home: Duration::from_secs(3),
            first_wait: Duration::from_millis(500),
            longest_wait: Duration::from_secs(30),
            resume_within: Duration::from_mins(1),
            together: Duration::from_millis(100),
            between_updates: Duration::from_millis(33),
            save: Duration::from_secs(5),
            remembered: Duration::from_hours(22),
        }
    }
}

impl Timing {
    /// Twice as long after each failure. Half of it is by chance, so that not all apps come back at the same moment.
    pub(crate) fn wait_after(&self, failures: u32) -> Duration {
        let longest = self.longest_wait.as_secs_f64();
        let wait = self.first_wait.as_secs_f64() * 2_f64.powi(i32::try_from(failures.min(20)).unwrap_or(20));
        Duration::from_secs_f64(wait.min(longest) * (0.5 + fastrand::f64() / 2.0))
    }
}

pub(crate) fn now_ms() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
}
