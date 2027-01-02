//! What one editor can ask of the hub, and when a version is saved.

use crate::editing_store::Saved;

const SECOND_MS: i64 = 1000;
const MINUTE_MS: i64 = 60 * SECOND_MS;
/// How long nobody has to change something before it becomes a version.
pub(crate) const PAUSE_MS: i64 = MINUTE_MS;
/// People who never pause still get a version this often.
pub(crate) const LONGEST_MS: i64 = 10 * MINUTE_MS;
/// Long enough for a phone that loses its connection for a moment.
pub(crate) const GONE_MS: i64 = 5 * SECOND_MS;
/// How long somebody without a connection can go on and come back with changes.
pub(crate) const KEPT_MS: i64 = 7 * 24 * 60 * MINUTE_MS;
/// Single changes of more than this are put together early.
pub(crate) const MOST_UNSAVED: usize = 8 * 1024 * 1024;

pub(crate) const MOST_PEOPLE: usize = 50;
pub(crate) const MOST_OPEN: usize = 200;
/// Of what an editor says about its cursor, in bytes.
pub(crate) const LONGEST_CURSOR: usize = 1024;

/// `left_at_ms` is when the last one left, and `None` while somebody is there or nobody was since the start.
pub(crate) fn is_due(saved: &Saved, left_at_ms: Option<i64>, unsaved: usize, now_ms: i64) -> bool {
    let (Some(since), Some(last)) = (saved.changed_since_ms, saved.changed_at_ms) else { return false };
    now_ms - last >= PAUSE_MS
        || now_ms - since >= LONGEST_MS
        || unsaved > MOST_UNSAVED
        || left_at_ms.is_some_and(|left| now_ms - left >= GONE_MS)
}

/// Whether nobody can come back with changes any more.
pub(crate) fn is_forgotten(saved: &Saved, now_ms: i64) -> bool {
    saved.changed_at_ms.is_none() && now_ms - saved.used_at_ms > KEPT_MS
}

/// How much one editor sends. More than an editor that sends everything at once needs, and it can save some up.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Allowance {
    /// Below zero after something large, which then has to be waited for.
    left: f64,
    at_ms: i64,
}

const EACH_SECOND: f64 = 60.0;
const SAVED_UP: f64 = 120.0;
/// This many bytes count like one message.
const BYTES: f64 = 16.0 * 1024.0;

impl Allowance {
    pub(crate) fn new(now_ms: i64) -> Self {
        Self { left: SAVED_UP, at_ms: now_ms }
    }

    #[expect(clippy::cast_precision_loss, reason = "both are small")]
    pub(crate) fn take(&mut self, bytes: usize, now_ms: i64) -> bool {
        let seconds = (now_ms - self.at_ms).max(0) as f64 / 1000.0;
        self.left = (self.left + seconds * EACH_SECOND).min(SAVED_UP);
        self.at_ms = now_ms;
        if self.left < 1.0 {
            return false;
        }
        self.left -= 1.0 + bytes as f64 / BYTES;
        true
    }
}

#[cfg(test)]
mod tests {
    use huxflux_kernel::{ArtifactId, DocumentId};

    use super::*;

    fn saved(since: Option<i64>, last: Option<i64>) -> Saved {
        Saved {
            artifact: ArtifactId::generate(),
            id: DocumentId::generate(),
            version: 1,
            deleted: 0,
            changed_since_ms: since,
            changed_at_ms: last,
            used_at_ms: 0,
        }
    }

    #[test]
    fn a_version_comes_after_a_pause_or_when_the_last_one_has_left() {
        let (pause, longest) = (PAUSE_MS, LONGEST_MS);
        for (since, last, left, now, expected) in [
            (None, None, Some(0), longest, false),
            (Some(0), Some(0), None, pause - 1, false),
            (Some(0), Some(0), None, pause, true),
            (Some(0), Some(longest - 1), None, longest - 1, false),
            (Some(0), Some(longest), None, longest, true),
            (Some(0), Some(0), Some(0), GONE_MS - 1, false),
            (Some(0), Some(0), Some(0), GONE_MS, true),
        ] {
            assert_eq!(
                is_due(&saved(since, last), left, 0, now),
                expected,
                "{since:?} {last:?} {left:?} {now}"
            );
        }
        assert!(is_due(&saved(Some(0), Some(0)), None, MOST_UNSAVED + 1, 0));
    }

    #[test]
    fn nothing_that_is_not_in_a_version_is_forgotten() {
        assert!(!is_forgotten(&saved(None, None), KEPT_MS));
        assert!(is_forgotten(&saved(None, None), KEPT_MS + 1));
        assert!(!is_forgotten(&saved(Some(0), Some(0)), KEPT_MS * 9));
    }

    #[test]
    fn nobody_sends_without_an_end() {
        let mut allowance = Allowance::new(0);
        assert_eq!((0..1000).filter(|_| allowance.take(0, 0)).count(), 120);
        assert_eq!((0..1000).filter(|_| allowance.take(0, 1000)).count(), 60, "a second later");
        let mut allowance = Allowance::new(0);
        assert!(allowance.take(4 * 1024 * 1024, 0), "one that is large is fine");
        assert!(!allowance.take(1, 1000));
        assert!(allowance.take(1, 3000));
        assert!(allowance.take(1, 0), "a clock that goes back changes nothing");
    }
}
