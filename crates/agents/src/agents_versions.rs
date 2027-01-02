//! A conversation can go back to an earlier moment. What it was before that stays as a version.

use std::collections::{BTreeMap, BTreeSet};

use huxflux_kernel::{EntryId, TurnId, VersionId};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{agents_seat::Seat, agents_sessions::HarnessSession};

/// A message that the user can go back to. Everything from that message on then leaves the conversation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Point {
    pub message: EntryId,
    pub turn: TurnId,
    /// The files can go back to that moment too.
    pub files: bool,
}

/// The conversation as it was before the user went to another moment of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = EarlierConversation)]
pub struct Version {
    pub id: VersionId,
    /// How many times the agent worked in it.
    pub turns: usize,
    /// The files can become what they were then too.
    pub files: bool,
    pub left_at_ms: i64,
}

/// Where a conversation goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Target {
    /// To just before this turn.
    Before(TurnId),
    Version(VersionId),
}

pub(crate) type Sessions = BTreeMap<Seat, HarnessSession>;

/// A version with everything needed to return to it.
#[derive(Clone, Debug)]
pub(crate) struct SavedVersion {
    pub(crate) id: VersionId,
    pub(crate) turns: BTreeSet<TurnId>,
    pub(crate) sessions: Sessions,
    pub(crate) saved: bool,
    pub(crate) left_at_ms: i64,
}

#[derive(Clone, Debug)]
pub(crate) struct PastTurn {
    pub(crate) id: TurnId,
    pub(crate) message: EntryId,
    pub(crate) hidden: bool,
    pub(crate) saved: bool,
    pub(crate) seat: Seat,
    pub(crate) session: Option<String>,
    pub(crate) cursor: Option<String>,
    pub(crate) tokens: Option<u64>,
    /// The positions of its first and last entry. Missing if it never began.
    pub(crate) entries: Option<(u64, u64)>,
}

impl PastTurn {
    /// The harness's conversation as it was when this turn ended.
    fn session_at_its_end(&self) -> Option<HarnessSession> {
        Some(HarnessSession {
            session: Some(self.session.clone()?),
            fork_at: Some(self.cursor.clone()?),
            seen: self.entries?.1,
            tokens: self.tokens,
            size: None,
        })
    }
}

/// What a harness can go on from in the conversation with only the turns `of`. Empty if there is nothing.
pub(crate) fn session_at_the_end(turns: &[PastTurn], of: &BTreeSet<TurnId>, seat: &Seat) -> HarnessSession {
    let of_seat = |turn: &&PastTurn| of.contains(&turn.id) && turn.seat == *seat;
    turns.iter().rev().filter(of_seat).find_map(PastTurn::session_at_its_end).unwrap_or_default()
}

/// What the harnesses know after a change of version.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Switched {
    pub(crate) now: Sessions,
    /// They know something that is no longer said, so they stay with the version that was left.
    pub(crate) left: Sessions,
}

/// `turns` are all of them, oldest first, and `next` those of the version to go to. `returning` are its own sessions.
///
/// A session goes to exactly one version. If two had it, one would get to know what was said in the other.
pub(crate) fn switch(
    turns: &[PastTurn],
    next: &BTreeSet<TurnId>,
    current: Sessions,
    returning: Sessions,
) -> Switched {
    let changed = turns.iter().filter(|turn| turn.hidden == next.contains(&turn.id));
    let first_change = changed.filter_map(|turn| turn.entries).map(|(first, _)| first).min();
    let mut switched = Switched::default();
    for (seat, session) in current {
        let still_fits = first_change.is_none_or(|first| session.seen < first);
        if still_fits && !returning.contains_key(&seat) {
            switched.now.insert(seat, session);
            continue;
        }
        switched.now.insert(seat.clone(), session_at_the_end(turns, next, &seat));
        if session.session.is_some() {
            switched.left.insert(seat, session);
        }
    }
    switched.now.extend(returning);
    switched
}

#[cfg(test)]
mod tests {
    use huxflux_kernel::{Account, AccountId};

    use super::*;

    fn seat(harness: &str) -> Seat {
        harness.parse().unwrap()
    }

    fn turn(number: u64, harness: &str, has_cursor: bool) -> PastTurn {
        PastTurn {
            id: TurnId::generate(),
            message: EntryId::generate(),
            hidden: false,
            saved: true,
            seat: seat(harness),
            session: Some(format!("{harness}-1")),
            cursor: has_cursor.then(|| format!("end-{number}")),
            tokens: Some(number * 100),
            entries: Some((number * 10, number * 10 + 9)),
        }
    }

    fn session(name: &str, seen: u64) -> HarnessSession {
        HarnessSession { session: Some(name.into()), fork_at: None, seen, tokens: Some(1), size: None }
    }

    fn sessions<const N: usize>(all: [(&str, HarnessSession); N]) -> Sessions {
        all.map(|(harness, session)| (seat(harness), session)).into()
    }

    fn first(turns: &[PastTurn], count: usize) -> BTreeSet<TurnId> {
        turns.iter().take(count).map(|turn| turn.id).collect()
    }

    #[test]
    fn a_session_that_knows_too_much_goes_on_from_the_end_of_an_earlier_turn() {
        let turns = [turn(1, "a", true), turn(2, "a", false), turn(3, "a", true)];
        let fork = |at: &str, seen, tokens| HarnessSession {
            session: Some("a-1".into()),
            fork_at: Some(at.into()),
            seen,
            tokens: Some(tokens),
            size: None,
        };
        let current = sessions([("a", session("a-1", 39))]);
        for (count, expected) in
            [(0, HarnessSession::default()), (1, fork("end-1", 19, 100)), (2, fork("end-1", 19, 100))]
        {
            let switched = switch(&turns, &first(&turns, count), current.clone(), Sessions::new());
            assert_eq!(switched.now, sessions([("a", expected)]), "{count}");
            assert_eq!(switched.left, current);
        }
    }

    #[test]
    fn a_session_that_ended_before_the_change_stays() {
        let turns = [turn(1, "a", true), turn(2, "b", true)];
        let (a, b) = (session("a-1", 19), session("b-1", 29));
        let current = sessions([("a", a.clone()), ("b", b.clone())]);
        let switched = switch(&turns, &first(&turns, 1), current, Sessions::new());
        assert_eq!(switched.now, sessions([("a", a), ("b", HarnessSession::default())]));
        assert_eq!(switched.left, sessions([("b", b)]));
    }

    #[test]
    fn a_session_that_heard_only_the_message_knows_too_much() {
        let stopped = PastTurn { entries: Some((10, 10)), ..turn(1, "a", false) };
        let current = sessions([("a", session("a-1", 10))]);
        let switched = switch(&[stopped], &BTreeSet::new(), current.clone(), Sessions::new());
        assert_eq!(switched, Switched { now: sessions([("a", HarnessSession::default())]), left: current });
    }

    #[test]
    fn returning_brings_back_the_sessions_that_were_left() {
        let mut turns = [turn(1, "a", true), turn(2, "a", true), turn(3, "a", true)];
        turns[1].hidden = true;
        let next = first(&turns, 2);
        let (old, new) = (session("a-1", 29), session("a-2", 39));
        let switched = switch(&turns, &next, sessions([("a", new.clone())]), sessions([("a", old.clone())]));
        assert_eq!(switched, Switched { now: sessions([("a", old)]), left: sessions([("a", new)]) });
    }

    #[test]
    fn another_account_knows_nothing_of_it() {
        let turns = [turn(1, "a", true)];
        let other = Seat { account: Account::Added(AccountId::generate()), ..seat("a") };
        let all = first(&turns, 1);
        assert!(session_at_the_end(&turns, &all, &seat("a")).session.is_some());
        assert_eq!(session_at_the_end(&turns, &all, &other), HarnessSession::default());
    }

    #[test]
    fn nothing_changes_without_a_change() {
        let turns = [turn(1, "a", true)];
        let current = sessions([("a", session("a-1", 19))]);
        let switched = switch(&turns, &first(&turns, 1), current.clone(), Sessions::new());
        assert_eq!(switched, Switched { now: current, left: Sessions::new() });
    }
}
