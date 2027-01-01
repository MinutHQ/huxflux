use std::{sync::Arc, time::Duration};

use jiff::Timestamp;
use tokio::{sync::watch, time::sleep};

/// The time for everything the hub saves. Tests can set it, to try a whole day in seconds.
#[derive(Clone, Debug, Default)]
pub struct Clock(Option<Arc<watch::Sender<Option<Timestamp>>>>);

impl Clock {
    /// Stands still until `advance`.
    pub fn stopped_at(now: Timestamp) -> Self {
        Self(Some(Arc::new(watch::Sender::new(Some(now)))))
    }

    pub fn now(&self) -> Timestamp {
        self.0.as_ref().and_then(|time| *time.borrow()).unwrap_or_else(Timestamp::now)
    }

    /// Does nothing to the real time.
    pub fn advance(&self, by: Duration) {
        if let Some(time) = &self.0 {
            time.send_modify(|time| {
                *time = time.map(|time| time.saturating_add(by).unwrap_or(Timestamp::MAX));
            });
        }
    }

    /// From now on, it is the real time.
    pub fn follow_real_time(&self) {
        if let Some(time) = &self.0 {
            time.send_replace(None);
        }
    }

    /// Returns once it is this time, in Unix milliseconds.
    pub async fn until(&self, at_ms: i64) {
        let mut changes = self.0.as_ref().map(|time| time.subscribe());
        loop {
            // Marked as seen before the look, so that no step of it is missed.
            let stands_still = changes.as_mut().is_some_and(|time| time.borrow_and_update().is_some());
            let left = at_ms.saturating_sub(self.now().as_millisecond());
            let Ok(left @ 1..) = u64::try_from(left) else { return };
            match &mut changes {
                Some(changes) if stands_still => drop(changes.changed().await),
                _ => sleep(Duration::from_millis(left)).await,
            }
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

    #[tokio::test(start_paused = true)]
    async fn waiting_follows_the_clock_that_is_used() {
        let clock = Clock::stopped_at(Timestamp::UNIX_EPOCH);
        let waiting = tokio::spawn({
            let clock = clock.clone();
            async move { clock.until(5000).await }
        });
        sleep(Duration::from_hours(1)).await;
        clock.advance(Duration::from_secs(4));
        sleep(Duration::from_hours(1)).await;
        assert!(!waiting.is_finished(), "only four seconds have passed");
        clock.advance(Duration::from_secs(1));
        waiting.await.unwrap();

        let waiting = tokio::spawn({
            let clock = clock.clone();
            async move { clock.until(6000).await }
        });
        sleep(Duration::from_hours(1)).await;
        clock.follow_real_time();
        waiting.await.unwrap();
        Clock::default().until(0).await;
    }
}
