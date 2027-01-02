//! When to ask a code host again.

pub(crate) const SECOND_MS: i64 = 1000;
pub(crate) const MINUTE_MS: i64 = 60 * SECOND_MS;
pub(crate) const HOUR_MS: i64 = 60 * MINUTE_MS;
const DAY_MS: i64 = 24 * HOUR_MS;

/// After publishing. Most pull requests are opened within seconds of it.
const FOLLOW_UPS_MS: [i64; 5] = [0, 5 * SECOND_MS, 15 * SECOND_MS, 45 * SECOND_MS, 2 * MINUTE_MS];
/// Work that has no pull request by then will probably never get one.
const GIVE_UP_MS: i64 = 7 * DAY_MS;

/// What is going on in one repository. All times are in milliseconds.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Situation {
    pub(crate) read: i64,
    pub(crate) published: Option<i64>,
    /// When work was last published that has no pull request yet.
    pub(crate) waiting_since: Option<i64>,
    /// When the newest commit with running checks was first seen.
    pub(crate) checks_since: Option<i64>,
    /// When something last happened to a pull request that is open.
    pub(crate) active: Option<i64>,
}

/// `None` if nothing is left to wait for.
pub(crate) fn next_read(now: &Situation) -> Option<i64> {
    let read = now.read;
    let follow_up = now
        .published
        .and_then(|published| FOLLOW_UPS_MS.into_iter().map(|after| published + after).find(|at| *at > read));
    let every = |steps: [(i64, i64); 2], last, since| {
        let step = steps.into_iter().find(|(until, _)| read - since < *until);
        read + step.map_or(last, |(_, wait)| wait)
    };
    let steps = [(10 * MINUTE_MS, 30 * SECOND_MS), (30 * MINUTE_MS, MINUTE_MS)];
    let checks = now.checks_since.map(|since| every(steps, 3 * MINUTE_MS, since));
    let waiting = now.waiting_since.filter(|since| read - since < GIVE_UP_MS);
    let steps = [(HOUR_MS, 3 * MINUTE_MS), (DAY_MS, 10 * MINUTE_MS)];
    let quiet = now.active.max(waiting).map(|active| every(steps, 30 * MINUTE_MS, active));
    [follow_up, checks, quiet].into_iter().flatten().min()
}

#[cfg(test)]
mod tests {
    use super::*;

    const S: i64 = SECOND_MS;
    const M: i64 = MINUTE_MS;

    fn at(read: i64) -> Situation {
        Situation { read, ..Situation::default() }
    }

    #[test]
    fn work_that_was_just_published_is_followed_closely_and_then_less() {
        let mut now = 0;
        let mut reads = Vec::new();
        for _ in 0..7 {
            let published = Some(1);
            let situation = Situation { published, waiting_since: published, ..at(now) };
            now = next_read(&situation).unwrap();
            reads.push(now - 1);
        }
        assert_eq!(reads, [0, 5 * S, 15 * S, 45 * S, 2 * M, 5 * M, 8 * M]);
    }

    #[test]
    fn it_ends_when_nothing_is_left() {
        assert_eq!(next_read(&Situation { published: Some(0), ..at(10 * M) }), None);
        let waiting = |days: i64| {
            let read = days * DAY_MS;
            next_read(&Situation { waiting_since: Some(0), ..at(read) }).map(|next| next - read)
        };
        assert_eq!((waiting(6), waiting(8)), (Some(30 * M), None));
    }

    #[test]
    fn running_checks_are_read_often_at_first_and_quiet_ones_rarely() {
        let after = |minutes: i64, checks: bool| {
            let since = Some(0);
            let checks_since = since.filter(|_| checks);
            let read = minutes * M;
            let situation = Situation { checks_since, active: since, ..at(read) };
            next_read(&situation).unwrap() - read
        };
        assert_eq!([after(1, true), after(20, true), after(50, true)], [30 * S, M, 3 * M]);
        assert_eq!([after(1, false), after(300, false), after(3000, false)], [3 * M, 10 * M, 30 * M]);
    }
}
