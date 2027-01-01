use std::{
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use jiff::Timestamp;

/// The time for everything the hub saves. Tests can set it, to try a whole day in seconds.
#[derive(Clone, Debug, Default)]
pub struct Clock(Option<Arc<Mutex<Option<Timestamp>>>>);

impl Clock {
    /// Stands still until `advance`.
    pub fn stopped_at(now: Timestamp) -> Self {
        Self(Some(Arc::new(Mutex::new(Some(now)))))
    }

    pub fn now(&self) -> Timestamp {
        match &self.0 {
            Some(time) => time.lock().unwrap_or_else(PoisonError::into_inner).unwrap_or_else(Timestamp::now),
            None => Timestamp::now(),
        }
    }

    /// Does nothing to the real time.
    pub fn advance(&self, by: Duration) {
        if let Some(time) = &self.0 {
            let mut time = time.lock().unwrap_or_else(PoisonError::into_inner);
            *time = time.map(|time| time.saturating_add(by).unwrap_or(Timestamp::MAX));
        }
    }

    /// From now on, it is the real time.
    pub fn follow_real_time(&self) {
        if let Some(time) = &self.0 {
            *time.lock().unwrap_or_else(PoisonError::into_inner) = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stopped_clock_can_go_on_with_the_real_time() {
        let clock = Clock::stopped_at(Timestamp::UNIX_EPOCH);
        let hub = clock.clone();
        clock.advance(Duration::from_secs(5));
        assert_eq!(hub.now().as_second(), 5);
        let before = Timestamp::now();
        clock.follow_real_time();
        clock.advance(Duration::from_hours(1));
        assert!(hub.now() >= before && hub.now() <= Timestamp::now());
    }
}
