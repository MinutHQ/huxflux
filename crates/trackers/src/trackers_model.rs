use std::collections::BTreeMap;

use huxflux_kernel::{ApiKey, Error, ProjectId, RepositoryId, Result, TaskId, TrackerId, is_protected};
use huxflux_tasks::Progress;
use serde::{Deserialize, Serialize};
use url::Url;
use utoipa::ToSchema;

use crate::{
    trackers_saved::{Saved, Settings, State},
    trackers_tracker::{Access, Issue, TrackerError, TrackerInfo},
};

/// Which issues become tasks. All that is given has to match.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[schema(as = IssueFilter)]
pub struct Filter {
    /// The name or key of a project or team in the issue tracker.
    pub project: Option<String>,
    pub label: Option<String>,
    /// Only those assigned to the person that the key belongs to.
    #[serde(default)]
    pub assigned_to_me: bool,
    /// Where the work on these belongs. Without one, the hub looks for the right one.
    pub repository: Option<RepositoryId>,
    /// The project in Huxflux that gets the tasks.
    pub into: Option<ProjectId>,
}

impl Filter {
    pub(crate) fn fits(&self, issue: &Issue) -> bool {
        let has = |all: &[String], wanted: &Option<String>| {
            let same = |wanted: &String| all.iter().any(|one| one.to_lowercase() == wanted.to_lowercase());
            wanted.as_ref().is_none_or(same)
        };
        has(&issue.projects, &self.project)
            && has(&issue.labels, &self.label)
            && (issue.is_mine || !self.assigned_to_me)
    }
}

/// What the hub writes to the issue tracker. Reading always goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
#[schema(as = IssueSends)]
#[expect(clippy::struct_excessive_bools, reason = "each is a switch of its own")]
pub struct Sends {
    /// Move the issue when the task moves.
    pub state: bool,
    /// A comment with the pull requests when the task is done.
    pub result: bool,
    /// What the user writes about the task.
    pub comments: bool,
    /// What agents write about it.
    pub agent_comments: bool,
}

impl Default for Sends {
    fn default() -> Self {
        Self { state: true, result: true, comments: true, agent_comments: false }
    }
}

#[derive(Clone, Debug, Deserialize, ToSchema)]
#[schema(as = NewTracker)]
pub struct NewConnection {
    /// The `id` of one of the trackers that the hub knows.
    pub tracker: String,
    /// Only if the tracker needs one, such as `https://acme.example.com`.
    #[schema(value_type = Option<String>)]
    pub address: Option<Url>,
    /// Only if the tracker needs one, such as an email address.
    pub account: Option<String>,
    /// Never returned.
    pub key: ApiKey,
    #[serde(default)]
    pub filters: Vec<Filter>,
    #[serde(default)]
    pub sends: Sends,
    /// The name of the state to use for each, such as `{"done": "In review"}`. Others are found by their kind.
    #[serde(default)]
    pub states: BTreeMap<Progress, String>,
}

/// What is missing stays as it is.
#[derive(Clone, Debug, Default, Deserialize, ToSchema)]
pub struct TrackerChange {
    pub key: Option<ApiKey>,
    /// Replaces the whole list.
    pub filters: Option<Vec<Filter>>,
    pub sends: Option<Sends>,
    /// Replaces all of them.
    pub states: Option<BTreeMap<Progress, String>>,
}

#[derive(Clone, Debug, Default, Deserialize, ToSchema)]
pub struct NewIssue {
    /// The address of the issue, or its key, such as `WEB-12`.
    pub issue: String,
    /// Needed for a key if several trackers are connected.
    pub tracker: Option<TrackerId>,
    /// Links this task and keeps its title and text. Without one, a task is created from the issue.
    pub task: Option<TaskId>,
    /// For a new task.
    pub project: Option<ProjectId>,
    /// For a new task. Without one, the hub looks for the right one.
    pub repository: Option<RepositoryId>,
}

/// Something that keeps the hub from asking a tracker.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[schema(as = TrackerTrouble)]
pub struct Trouble {
    pub code: String,
    pub message: String,
}

impl From<&TrackerError> for Trouble {
    fn from(error: &TrackerError) -> Self {
        Self { code: error.kind.code().into(), message: error.message.clone() }
    }
}

/// An issue tracker that the user connected. Never has the key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = TrackerConnection)]
pub struct Connection {
    pub id: TrackerId,
    pub tracker: String,
    #[schema(value_type = Option<String>)]
    pub address: Option<Url>,
    pub account: Option<String>,
    /// Who the key belongs to. Missing until the tracker was asked.
    pub person: Option<String>,
    pub filters: Vec<Filter>,
    pub sends: Sends,
    pub states: BTreeMap<Progress, String>,
    pub problem: Option<Trouble>,
    /// Why issues that match the filters can't be found.
    pub filter_problem: Option<Trouble>,
    /// Nothing is asked before this.
    pub waits_until_ms: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = TrackerOverview)]
pub struct Overview {
    /// Those that can be connected.
    pub trackers: Vec<TrackerInfo>,
    pub connections: Vec<Connection>,
}

pub(crate) fn check_connection(info: TrackerInfo, new: NewConnection) -> Result<Saved> {
    let address = new.address.filter(|_| info.needs_address);
    if info.needs_address && !address.as_ref().is_some_and(is_protected) {
        return Err(Error::invalid("invalid_address", "Give the tracker's address, starting with https."));
    }
    // The address is shown in apps.
    if address.as_ref().is_some_and(|address| !address.username().is_empty() || address.password().is_some())
    {
        return Err(Error::invalid("password_in_address", "Give the password as the key instead."));
    }
    let account = new.account.filter(|_| info.needs_account);
    let account = account.map(|account| account.trim().to_owned()).filter(|account| !account.is_empty());
    if info.needs_account && account.is_none() {
        return Err(Error::invalid("account_missing", "This tracker needs the account that the key is for."));
    }
    let settings = Settings { filters: new.filters, sends: new.sends, states: new.states };
    Ok(Saved {
        id: TrackerId::generate(),
        tracker: new.tracker,
        access: Access { address, account, key: new.key, person: None },
        settings: check_settings(settings)?,
        state: State::default(),
    })
}

pub(crate) fn check_settings(mut settings: Settings) -> Result<Settings> {
    let tidy = |text: &mut Option<String>| {
        *text = text.take().map(|text| text.trim().to_owned()).filter(|text| !text.is_empty());
    };
    for filter in &mut settings.filters {
        tidy(&mut filter.project);
        tidy(&mut filter.label);
        if filter.project.is_none() && filter.label.is_none() && !filter.assigned_to_me {
            return Err(Error::invalid("invalid_filter", "Say which issues you want. This would be all."));
        }
    }
    if settings.filters.len() > 20 {
        return Err(Error::invalid("too_many_filters", "These are too many filters."));
    }
    let mut names: Vec<_> = settings.states.values().map(|name| name.trim().to_lowercase()).collect();
    names.sort_unstable();
    if names.iter().any(String::is_empty) || names.windows(2).any(|two| two.first() == two.last()) {
        return Err(Error::invalid("invalid_states", "Give each a state of its own."));
    }
    Ok(settings)
}

pub(crate) fn tracker_not_found() -> Error {
    Error::not_found("tracker_not_found", "There is no such connection to an issue tracker.")
}

#[cfg(test)]
mod tests {
    use super::*;

    const INFO: TrackerInfo =
        TrackerInfo { id: "own", name: "Own", needs_address: true, needs_account: true };

    fn new(address: &str, account: &str) -> NewConnection {
        NewConnection {
            tracker: "own".into(),
            address: address.parse().ok(),
            account: Some(account.into()),
            key: ApiKey::try_from("k".to_owned()).unwrap(),
            filters: Vec::new(),
            sends: Sends::default(),
            states: BTreeMap::new(),
        }
    }

    #[test]
    fn a_key_is_only_sent_where_nobody_can_read_it() {
        let code = |new| check_connection(INFO, new).map_err(|error| error.code()).err();
        assert_eq!(code(new("https://a.example.com", "me")), None);
        assert_eq!(code(new("http://127.0.0.1:1", "me")), None);
        assert_eq!(code(new("http://a.example.com", "me")), Some("invalid_address"));
        assert_eq!(code(new("", "me")), Some("invalid_address"));
        assert_eq!(code(new("https://me:pass@a.example.com", "me")), Some("password_in_address"));
        assert_eq!(code(new("https://a.example.com", " ")), Some("account_missing"));
        let hosted = TrackerInfo { needs_address: false, needs_account: false, ..INFO };
        let access = check_connection(hosted, new("https://a.example.com", "me")).unwrap().access;
        assert_eq!((access.address, access.account), (None, None));
    }

    fn issue() -> Issue {
        Issue {
            id: "1".into(),
            key: "WEB-1".into(),
            url: "https://x/WEB-1".into(),
            title: "Fix".into(),
            text: String::new(),
            state: crate::IssueState { name: "In Review".into(), progress: Progress::Started },
            priority: None,
            labels: vec!["Agent".into()],
            projects: vec!["WEB".into(), "Website".into()],
            is_mine: false,
            version: "1".into(),
        }
    }

    #[test]
    fn everything_in_a_filter_has_to_match() {
        let filter = |project: Option<&str>, label: Option<&str>, assigned_to_me| Filter {
            project: project.map(Into::into),
            label: label.map(Into::into),
            assigned_to_me,
            ..Filter::default()
        };
        for (filter, expected) in [
            (filter(Some("web"), None, false), true),
            (filter(Some("website"), Some("agent"), false), true),
            (filter(Some("web"), Some("bug"), false), false),
            (filter(Some("api"), Some("agent"), false), false),
            (filter(Some("web"), None, true), false),
        ] {
            assert_eq!(filter.fits(&issue()), expected, "{filter:?}");
        }
        let settings = |filter| Settings { filters: vec![filter], ..Settings::default() };
        assert!(check_settings(settings(filter(Some(" "), None, false))).is_err());
        assert!(check_settings(settings(filter(None, None, true))).is_ok());
    }

    #[test]
    fn each_state_has_one_meaning() {
        let states = |names: [&str; 2]| {
            let states = [Progress::Done, Progress::Closed].into_iter().zip(names.map(str::to_owned));
            check_settings(Settings { states: states.collect(), ..Settings::default() }).is_ok()
        };
        assert!(states(["Done", "Canceled"]));
        assert!(!states(["Done", "done "]));
        assert!(!states(["Done", " "]));
    }
}
