use huxflux_kernel::ClientId;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

pub(crate) const PAIRING_CODE_LIFETIME_MS: i64 = 10 * 60 * 1000;
const WINDOW_MS: i64 = 60 * 1000;
const WRONG_CODES_PER_WINDOW: u32 = 20;

/// What a pairing code adds. A code for one kind can't be used for the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Device {
    /// Runs agents.
    Machine,
    /// Uses the API.
    Client,
}

impl Device {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Machine => "machine",
            Self::Client => "client",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct PairingCode {
    pub code: String,
    pub expires_at_ms: i64,
}

/// An app or script that uses the API.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Client {
    pub id: ClientId,
    pub name: String,
    pub created_at_ms: i64,
}

/// Wrong codes in the current minute, from everyone together. An address is easy to change, a clock isn't.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Window {
    started_at_ms: i64,
    wrong: u32,
}

impl Window {
    /// Counts the attempt as wrong until `forgive`, so that many at the same time can't pass the limit.
    pub(crate) fn attempt(&mut self, now_ms: i64) -> bool {
        // Also when the clock was set back, or pairing would be blocked until it catches up.
        if !(0..WINDOW_MS).contains(&(now_ms - self.started_at_ms)) {
            *self = Self { started_at_ms: now_ms, wrong: 0 };
        }
        if self.wrong >= WRONG_CODES_PER_WINDOW {
            return false;
        }
        self.wrong += 1;
        true
    }

    pub(crate) fn forgive(&mut self) {
        self.wrong = self.wrong.saturating_sub(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: i64 = 1_000_000;

    #[test]
    fn wrong_codes_are_limited_per_minute() {
        let mut window = Window::default();
        assert_eq!((0..100).filter(|_| window.attempt(NOW)).count(), 20);
        assert!(!window.attempt(NOW + WINDOW_MS - 1));
        assert!(window.attempt(NOW + WINDOW_MS));
    }

    #[test]
    fn right_codes_are_not_limited() {
        let mut window = Window::default();
        for _ in 0..100 {
            assert!(window.attempt(NOW));
            window.forgive();
        }
    }

    #[test]
    fn a_clock_that_is_set_back_does_not_block_pairing() {
        let mut window = Window::default();
        while window.attempt(NOW) {}
        assert!(window.attempt(NOW - 1));
    }
}
