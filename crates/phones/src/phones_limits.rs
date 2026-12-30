use std::{
    collections::HashMap,
    sync::{Mutex, PoisonError},
};

use crate::phones_seal::Hash;

/// So many at once, and one more each `every_ms`.
#[derive(Clone, Copy, Debug)]
struct Rate {
    at_once: i64,
    every_ms: i64,
}

/// Anyone can run a hub, so nothing here depends on trusting one.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Phones that are remembered.
    pub phones: u64,
    /// Messages each second, of all hubs together.
    pub total: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self { phones: 1_000_000, total: 200 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Counted {
    All,
    Registrations,
    /// To phones that have never got anything. Apple disconnects whoever sends to many wrong ones.
    Unproven,
    Hub(Hash),
    Address(Hash),
    /// Apple's advice is at most three each hour.
    Silent(Hash),
}

pub(crate) struct Counters {
    total: Rate,
    /// When each has all its room again. Those that have it already are not kept.
    full_at: Mutex<HashMap<Counted, i64>>,
}

impl Counters {
    pub(crate) fn new(limits: Limits) -> Self {
        let each_second = i64::from(limits.total.clamp(1, 1000));
        let total = Rate { at_once: each_second * 5, every_ms: 1000 / each_second };
        Self { total, full_at: Mutex::default() }
    }

    const fn rate(&self, counted: Counted) -> Rate {
        match counted {
            Counted::All => self.total,
            Counted::Registrations | Counted::Unproven => Rate { at_once: 100, every_ms: 100 },
            Counted::Hub(_) => Rate { at_once: 200, every_ms: 2_000 },
            Counted::Address(_) => Rate { at_once: 60, every_ms: 30_000 },
            Counted::Silent(_) => Rate { at_once: 3, every_ms: 20 * 60 * 1000 },
        }
    }

    /// Counts one, or says after how many seconds there is room.
    pub(crate) fn count(&self, counted: Counted, now_ms: i64) -> Result<(), u64> {
        let Rate { at_once, every_ms } = self.rate(counted);
        let mut full_at = self.full_at.lock().unwrap_or_else(PoisonError::into_inner);
        let next = full_at.get(&counted).copied().unwrap_or(now_ms).max(now_ms) + every_ms;
        let too_early_ms = next - now_ms - at_once * every_ms;
        if too_early_ms > 0 {
            return Err(u64::try_from(too_early_ms).unwrap_or_default().div_ceil(1000));
        }
        full_at.insert(counted, next);
        Ok(())
    }

    pub(crate) fn tidy(&self, now_ms: i64) {
        self.full_at.lock().unwrap_or_else(PoisonError::into_inner).retain(|_, full_at| *full_at > now_ms);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn some_at_once_and_then_one_at_a_time() {
        let counters = Counters::new(Limits::default());
        let (one, other) = (Counted::Address([1; 32]), Counted::Address([2; 32]));
        for _ in 0..60 {
            assert_eq!(counters.count(one, 0), Ok(()));
        }
        assert_eq!(counters.count(one, 0), Err(30));
        assert_eq!(counters.count(one, 29_999), Err(1));
        assert_eq!(counters.count(one, 30_000), Ok(()));
        assert_eq!(counters.count(one, 30_000), Err(30));
        assert_eq!(counters.count(other, 30_000), Ok(()), "each has its own");
        counters.tidy(60_000);
        assert_eq!(counters.full_at.lock().unwrap().len(), 1, "what is full again is forgotten");
        assert_eq!(counters.count(one, 60_000), Ok(()));
        assert_eq!(counters.count(one, 60_000), Err(30), "and only that");
    }
}
