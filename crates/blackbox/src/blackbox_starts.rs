//! Counts how often the hub couldn't start, also when the whole program is started again each time.

use serde::{Deserialize, Serialize};

use crate::blackbox_folder::Blackbox;

const FILE: &str = "starts.json";
/// A short problem, such as a full disk that is cleaned up, tells nobody.
const SEVERAL: u32 = 5;
/// Tries that are further apart don't belong together.
const TOGETHER_MS: i64 = 60 * 60 * 1000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Starts {
    pub failed: u32,
    last_ms: i64,
    told: bool,
}

impl Starts {
    fn fail(mut self, now_ms: i64) -> Self {
        if !(0..TOGETHER_MS).contains(&(now_ms - self.last_ms)) {
            self = Self::default();
        }
        Self { failed: self.failed.saturating_add(1), last_ms: now_ms, ..self }
    }

    /// Once for each time that it stops working.
    pub const fn is_to_tell(self) -> bool {
        self.failed >= SEVERAL && !self.told
    }
}

impl Blackbox {
    /// The hub couldn't start, or ended soon after.
    pub fn start_failed(&self, now_ms: i64) -> Starts {
        let starts = self.read::<Starts>(FILE).unwrap_or_default().fail(now_ms);
        self.write(FILE, &starts).ok();
        starts
    }

    /// The user knows that it can't start.
    pub fn told(&self, starts: Starts) {
        self.write(FILE, &Starts { told: true, ..starts }).ok();
    }

    /// It works, so a later problem is a new one.
    pub fn started(&self) {
        self.delete(FILE).ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn several_tries_in_a_row_are_told_once() {
        let mut starts = Starts::default();
        let mut told = Vec::new();
        for now_ms in 1..=8 {
            starts = starts.fail(now_ms * 10_000);
            if starts.is_to_tell() {
                told.push(starts.failed);
                starts.told = true;
            }
        }
        assert_eq!(told, [5]);
        let later = starts.fail(80_000 + TOGETHER_MS);
        assert_eq!((later.failed, later.told), (1, false), "a new problem");
        assert_eq!(starts.fail(0).failed, 1, "the clock was set back");
    }
}
