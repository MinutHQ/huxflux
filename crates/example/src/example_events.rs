//! Everything that the hub tells, as it arrives, and when nothing more comes.

use std::{
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use huxflux_testkit::{Client, Frame};
use tokio::{
    sync::watch,
    time::{Instant, timeout, timeout_at},
};

/// Without news for this long, a step has had all of its effects.
const QUIET: Duration = Duration::from_millis(400);
const LONGEST: Duration = Duration::from_secs(20);

pub(crate) struct Heard {
    frames: Arc<Mutex<Vec<Frame>>>,
    newest: watch::Receiver<u64>,
}

impl Heard {
    pub(crate) async fn follow(client: &Client) -> Self {
        let mut events = client.follow("?after=0").await;
        let (sender, newest) = watch::channel(0);
        let frames = Arc::new(Mutex::default());
        let all: Arc<Mutex<Vec<Frame>>> = Arc::clone(&frames);
        tokio::spawn(async move {
            while let Some(frame) = events.next_whenever().await {
                let seq = frame.id.unwrap_or_default();
                all.lock().unwrap_or_else(PoisonError::into_inner).push(frame);
                sender.send_replace(seq);
            }
        });
        Self { frames, newest }
    }

    pub(crate) fn frames(&self) -> MutexGuard<'_, Vec<Frame>> {
        self.frames.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn newest(&self) -> u64 {
        *self.newest.borrow()
    }

    /// For a mistake in the story.
    pub(crate) fn last(&self) -> String {
        let frames = self.frames();
        let last = frames.iter().skip(frames.len().saturating_sub(8));
        last.map(|frame| format!("{} {}", frame.kind, frame.data)).collect::<Vec<_>>().join("\n")
    }

    /// Until this event, if it is known how many there will be, or until nothing more comes. Returns false if that event
    /// didn't come.
    pub(crate) async fn settle(&mut self, expected: Option<u64>) -> bool {
        let end = Instant::now() + LONGEST;
        let is_there = |newest: &u64| expected.is_some_and(|expected| *newest >= expected);
        while !is_there(&self.newest.borrow_and_update()) {
            let wait = if expected.is_some() { QUIET * 5 } else { QUIET };
            let changed = timeout_at(end, timeout(wait, self.newest.changed())).await;
            if !matches!(changed, Ok(Ok(Ok(())))) {
                return expected.is_none();
            }
        }
        true
    }
}
