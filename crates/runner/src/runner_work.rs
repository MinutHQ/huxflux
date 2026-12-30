//! When agents worked in which folder. Tells who made a folder that nobody announced.

use std::{
    collections::{HashMap, VecDeque},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use jiff::Timestamp;
use tokio::sync::Notify;

use crate::runner_commands::lock;

/// Enough, because a new folder is looked for after every turn.
const REMEMBERED: usize = 8;

#[derive(Default)]
pub(crate) struct Work(Mutex<HashMap<PathBuf, Place>>);

#[derive(Default)]
struct Place {
    turns: VecDeque<Turn>,
    ended: Arc<Notify>,
}

struct Turn {
    began_ms: i64,
    ended_ms: Option<i64>,
}

impl Work {
    pub(crate) fn began(&self, folder: &Path, at: Timestamp) {
        let mut places = lock(&self.0);
        let place = places.entry(folder.to_owned()).or_default();
        place.turns.push_back(Turn { began_ms: at.as_millisecond(), ended_ms: None });
        if place.turns.len() > REMEMBERED {
            place.turns.pop_front();
        }
    }

    pub(crate) fn ended(&self, folder: &Path, at: Timestamp) {
        let mut places = lock(&self.0);
        let place = places.entry(folder.to_owned()).or_default();
        if let Some(turn) = place.turns.back_mut() {
            turn.ended_ms = Some(at.as_millisecond());
        }
        place.ended.notify_one();
    }

    /// Notified after every turn in this folder. Only one task can wait for it.
    pub(crate) fn after_turns(&self, folder: &Path) -> Arc<Notify> {
        Arc::clone(&lock(&self.0).entry(folder.to_owned()).or_default().ended)
    }

    /// `at_ms` is in whole seconds, so it can seem to be just before the turn.
    pub(crate) fn was_busy(&self, folder: &Path, at_ms: i64) -> bool {
        lock(&self.0).get(folder).is_some_and(|place| {
            place.turns.iter().any(|turn| {
                turn.began_ms / 1000 * 1000 <= at_ms && turn.ended_ms.is_none_or(|ended| at_ms <= ended)
            })
        })
    }

    pub(crate) fn forget(&self, folder: &Path) {
        lock(&self.0).remove(folder);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ms: i64) -> Timestamp {
        Timestamp::from_millisecond(ms).unwrap()
    }

    #[test]
    fn a_folder_is_busy_during_its_turns() {
        let work = Work::default();
        let folder = Path::new("/a");
        work.began(folder, at(10_700));
        assert!(work.was_busy(folder, 10_000), "the same second");
        assert!(!work.was_busy(folder, 9_000));
        assert!(work.was_busy(folder, 99_000), "it is still running");
        work.ended(folder, at(12_300));
        work.began(folder, at(20_000));
        for (time, expected) in [(12_000, true), (13_000, false), (19_000, false), (20_000, true)] {
            assert_eq!(work.was_busy(folder, time), expected, "{time}");
        }
        assert!(!work.was_busy(Path::new("/b"), 10_000));
    }
}
