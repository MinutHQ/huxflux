//! When to ask an issue tracker again. Pure.

use huxflux_tasks::Progress;

pub(crate) const SECOND_MS: i64 = 1000;
pub(crate) const MINUTE_MS: i64 = 60 * SECOND_MS;
pub(crate) const HOUR_MS: i64 = 60 * MINUTE_MS;
const DAY_MS: i64 = 24 * HOUR_MS;

/// How often to look for new issues that match a filter.
pub(crate) const FILTERS_MS: i64 = 5 * MINUTE_MS;
/// The clocks and the search of a tracker can be a little behind.
const OVERLAP_MS: i64 = 2 * MINUTE_MS;

/// `changed` is when the task or the issue last moved. `None` if there is nothing left to wait for.
pub(crate) fn next_read(read: i64, changed: i64, task: Progress) -> Option<i64> {
    let quiet = read - changed;
    let wait = match task {
        _ if quiet < 10 * MINUTE_MS => MINUTE_MS,
        Progress::Started => 2 * MINUTE_MS,
        Progress::Open if quiet < DAY_MS => 5 * MINUTE_MS,
        Progress::Open => 15 * MINUTE_MS,
        // Someone may open it again.
        Progress::Done | Progress::Closed if quiet < 7 * DAY_MS => HOUR_MS,
        Progress::Done | Progress::Closed => return None,
    };
    Some(read + wait)
}

/// How far back to look for changes. Everything, if the hub's clock went back.
pub(crate) fn changed_within(read: Option<i64>, now_ms: i64) -> Option<i64> {
    let since = now_ms - read?;
    (since >= 0).then_some(since + OVERLAP_MS)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_worked_on_is_read_more_often() {
        let after = |quiet, task| next_read(quiet, 0, task).map(|next| (next - quiet) / MINUTE_MS);
        for progress in Progress::ALL {
            assert_eq!(after(MINUTE_MS, progress), Some(1), "{progress:?}");
        }
        let later = |quiet| Progress::ALL.map(|progress| after(quiet, progress));
        assert_eq!(later(HOUR_MS), [Some(5), Some(2), Some(60), Some(60)]);
        assert_eq!(later(8 * DAY_MS), [Some(15), Some(2), None, None]);
    }

    #[test]
    fn nothing_falls_between_two_reads() {
        assert_eq!(changed_within(None, 5), None);
        assert_eq!(changed_within(Some(5), 5), Some(OVERLAP_MS));
        assert_eq!(changed_within(Some(0), HOUR_MS), Some(HOUR_MS + OVERLAP_MS));
        assert_eq!(changed_within(Some(6), 5), None);
    }
}
