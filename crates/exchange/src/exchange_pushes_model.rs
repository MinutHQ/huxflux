use huxflux_kernel::{AgentId, ArtifactId, ServerId};

/// Longer than a server usually needs to come back.
const WAITS_MS: [i64; 5] = [30_000, 120_000, 600_000, 3_600_000, 6 * 3_600_000];

/// A version on its way to another server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Push {
    /// Stays the same until the answer is known, so that a lost answer never makes two artifacts.
    pub(crate) key: String,
    pub(crate) artifact: ArtifactId,
    pub(crate) server: ServerId,
    /// For a new artifact there. Otherwise it is the next version of the linked one.
    pub(crate) space: Option<String>,
    pub(crate) version: u32,
    /// Who wants it, if it isn't the user.
    pub(crate) agent: Option<AgentId>,
    pub(crate) failures: u32,
}

/// How long to wait after so many failures. `None` to give up.
pub(crate) fn wait_ms(failures: u32) -> Option<i64> {
    WAITS_MS.get(usize::try_from(failures).ok()?.checked_sub(1)?).copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_waits_longer_each_time_and_then_gives_up() {
        let waits: Vec<_> = (0..=6).map(wait_ms).collect();
        assert_eq!(waits[1], Some(30_000));
        assert!(waits[1..=5].is_sorted_by(|a, b| a < b));
        assert_eq!((waits[0], waits[6]), (None, None));
    }
}
