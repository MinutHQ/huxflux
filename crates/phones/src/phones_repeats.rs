use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
};

use crate::phones_seal::Hash;

/// Hubs try again for longer, but by then the new one replaces the old one on the phone.
const REMEMBER_MS: i64 = 60 * 60 * 1000;
const MOST: usize = 200_000;

/// What was sent a short time ago, as hashes and only in memory. So a hub that missed the answer sends nothing twice.
#[derive(Default)]
pub(crate) struct Repeats(Mutex<HashMap<Hash, Entry>>);

struct Entry {
    is_sent: bool,
    until_ms: i64,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Seen {
    New,
    /// The first one has no answer yet.
    Sending,
    Sent,
}

impl Repeats {
    pub(crate) fn start(&self, message: Hash, now_ms: i64) -> Seen {
        let mut entries = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match entries.get(&message).filter(|entry| entry.until_ms > now_ms) {
            Some(Entry { is_sent: true, .. }) => return Seen::Sent,
            Some(_) => return Seen::Sending,
            None => {}
        }
        if entries.len() < MOST {
            entries.insert(message, Entry { is_sent: false, until_ms: now_ms + REMEMBER_MS });
        }
        Seen::New
    }

    /// After a failure it may be sent again.
    pub(crate) fn finish(&self, message: &Hash, is_sent: bool) {
        let mut entries = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if !is_sent {
            entries.remove(message);
        } else if let Some(entry) = entries.get_mut(message) {
            entry.is_sent = true;
        }
    }

    pub(crate) fn tidy(&self, now_ms: i64) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).retain(|_, entry| entry.until_ms > now_ms);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_message_is_sent_again_only_after_a_failure_or_much_later() {
        let (repeats, message) = (Repeats::default(), [1; 32]);
        assert_eq!(repeats.start(message, 0), Seen::New);
        assert_eq!(repeats.start(message, 0), Seen::Sending);
        repeats.finish(&message, false);
        assert_eq!(repeats.start(message, 0), Seen::New);
        repeats.finish(&message, true);
        assert_eq!(repeats.start(message, REMEMBER_MS - 1), Seen::Sent);
        assert_eq!(repeats.start([2; 32], 0), Seen::New);
        repeats.tidy(REMEMBER_MS);
        assert_eq!(repeats.start(message, REMEMBER_MS), Seen::New);
    }
}
