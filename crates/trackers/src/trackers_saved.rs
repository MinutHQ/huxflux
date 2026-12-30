//! What is kept about a connection and its links.

use std::collections::BTreeMap;

use huxflux_kernel::{CommentId, Limit, TaskId, TrackerId};
use huxflux_tasks::Progress;
use serde::{Deserialize, Serialize};

use crate::{
    trackers_model::{Connection, Filter, Sends, Trouble},
    trackers_tracker::{Access, IssueState, Person},
};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Settings {
    pub(crate) filters: Vec<Filter>,
    pub(crate) sends: Sends,
    pub(crate) states: BTreeMap<Progress, String>,
}

impl Settings {
    /// What this state means for the task, if the user has given it a meaning.
    pub(crate) fn progress(&self, state: &IssueState) -> Progress {
        let chosen = self.states.iter().find(|(_, name)| name.eq_ignore_ascii_case(&state.name));
        chosen.map_or(state.progress, |(progress, _)| *progress)
    }
}

/// How the hub gets on with a connection.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct State {
    pub(crate) person: Option<(String, String)>,
    pub(crate) failures: u32,
    pub(crate) wait_until_ms: i64,
    pub(crate) problem: Option<Trouble>,
    pub(crate) limit: Option<Limit>,
    pub(crate) filter_problem: Option<Trouble>,
    pub(crate) filters_next_at_ms: i64,
    /// When the last search began that was read to its end.
    pub(crate) filters_read_at_ms: Option<i64>,
    pub(crate) search: Option<Search>,
}

/// A search with more pages to read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Search {
    pub(crate) began_at_ms: i64,
    pub(crate) changed_within_ms: Option<i64>,
    /// Missing for the first page.
    pub(crate) page: Option<String>,
}

/// A connection with its key. Only for the store and for asking.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Saved {
    pub(crate) id: TrackerId,
    pub(crate) tracker: String,
    pub(crate) access: Access,
    pub(crate) settings: Settings,
    pub(crate) state: State,
}

impl Saved {
    pub(crate) fn shown(self) -> Connection {
        let Self { id, tracker, access, settings, state } = self;
        Connection {
            id,
            tracker,
            address: access.address,
            account: access.account,
            person: state.person.map(|(_, name)| name),
            filters: settings.filters,
            sends: settings.sends,
            states: settings.states,
            problem: state.problem,
            filter_problem: state.filter_problem,
            waits_until_ms: Some(state.wait_until_ms).filter(|until| *until > 0),
        }
    }

    pub(crate) fn belongs_to(&mut self, person: Person) {
        self.access.person = Some(person.id.clone());
        self.state.person = Some((person.id, person.name));
    }
}

/// A task and its issue, and how far both are exchanged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Link {
    pub(crate) task: TaskId,
    pub(crate) connection: TrackerId,
    pub(crate) key: String,
    /// The tracker's own ID. Missing until the issue was read.
    pub(crate) issue: Option<String>,
    pub(crate) state: LinkState,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct LinkState {
    pub(crate) version: String,
    /// Where the tracker says that the issue is.
    pub(crate) now: IssueState,
    /// The hub moved it away from here. Some trackers still say so for a moment.
    pub(crate) moved_from: Option<(IssueState, i64)>,
    /// Where both were when they last agreed.
    pub(crate) seen_task: Progress,
    pub(crate) seen_issue: Progress,
    /// The newest comment of the task that was sent, or that doesn't have to be.
    pub(crate) handled: Option<CommentId>,
    /// It was sent, but may not have arrived.
    pub(crate) sending: Option<CommentId>,
    pub(crate) wants_comments: bool,
    /// The comment about the result was written.
    pub(crate) told_result: bool,
    /// Missing if it should be read at once.
    pub(crate) read_at_ms: Option<i64>,
    pub(crate) changed_at_ms: i64,
    pub(crate) failures: u32,
    pub(crate) wait_until_ms: i64,
}

impl LinkState {
    /// Before the issue was read. Nothing of the task's past is sent, except where it is now.
    pub(crate) fn new(handled: Option<CommentId>, now_ms: i64) -> Self {
        Self {
            version: String::new(),
            now: IssueState { name: String::new(), progress: Progress::Open },
            moved_from: None,
            seen_task: Progress::Open,
            seen_issue: Progress::Open,
            handled,
            sending: None,
            wants_comments: false,
            told_result: false,
            read_at_ms: None,
            changed_at_ms: now_ms,
            failures: 0,
            wait_until_ms: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_user_can_give_a_state_another_meaning() {
        let state = IssueState { name: "In Review".into(), progress: Progress::Started };
        let states = BTreeMap::from([(Progress::Done, "in review".to_owned())]);
        assert_eq!(Settings { states, ..Settings::default() }.progress(&state), Progress::Done);
        assert_eq!(Settings::default().progress(&state), Progress::Started);
    }
}
