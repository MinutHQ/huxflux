//! What Jira answers, in the words of the standard.

use huxflux_tasks::Progress;
use huxflux_trackers::{Issue, IssueComment, IssueState};
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::Value;
use url::Url;

use crate::jira_documents::read;

/// Why Jira refused something. It can say it for the request or for single fields.
pub(crate) fn why(body: &Value) -> Option<String> {
    let texts = body.get("errorMessages").and_then(Value::as_array).into_iter().flatten();
    let fields = body.get("errors").and_then(Value::as_object).into_iter().flat_map(|all| all.values());
    let all: Vec<_> = texts.chain(fields).filter_map(Value::as_str).collect();
    (!all.is_empty()).then(|| all.join(" "))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct User {
    pub(crate) account_id: String,
    #[serde(default)]
    pub(crate) display_name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Status {
    name: String,
    status_category: Category,
}

#[derive(Deserialize)]
struct Category {
    key: String,
}

impl From<Status> for IssueState {
    fn from(status: Status) -> Self {
        // It has no category for what won't be done, so that counts as done too.
        let progress = match status.status_category.key.as_str() {
            "indeterminate" => Progress::Started,
            "done" => Progress::Done,
            _ => Progress::Open,
        };
        Self { name: status.name, progress }
    }
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

#[derive(Deserialize)]
struct Project {
    key: String,
    name: String,
}

#[derive(Deserialize)]
pub(crate) struct Read {
    id: String,
    key: String,
    fields: Fields,
}

#[derive(Deserialize)]
struct Fields {
    #[serde(default)]
    summary: String,
    #[serde(default)]
    description: Value,
    status: Status,
    priority: Option<Named>,
    #[serde(default)]
    labels: Vec<String>,
    #[serde(default)]
    updated: String,
    project: Option<Project>,
    assignee: Option<User>,
}

impl Read {
    pub(crate) const FIELDS: [&str; 8] =
        ["summary", "description", "status", "priority", "labels", "updated", "project", "assignee"];

    pub(crate) fn issue(self, page: &impl Fn(&str) -> Url, me: Option<&str>) -> Issue {
        let Fields { summary, description, status, priority, labels, updated, project, assignee } =
            self.fields;
        Issue {
            url: page(&self.key).into(),
            id: self.id,
            key: self.key,
            title: summary,
            text: read(&description),
            state: status.into(),
            priority: priority.map(|priority| priority.name),
            labels,
            projects: project.into_iter().flat_map(|project| [project.key, project.name]).collect(),
            is_mine: me.is_some() && assignee.as_ref().map(|user| user.account_id.as_str()) == me,
            version: updated,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Fetched {
    pub(crate) issues: Vec<Read>,
    #[serde(default)]
    issue_errors: Vec<Failure>,
}

#[derive(Deserialize)]
struct Failure {
    id: Option<String>,
}

impl Fetched {
    pub(crate) fn failed(&self) -> Vec<String> {
        self.issue_errors.iter().filter_map(|failure| failure.id.clone()).collect()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Searched {
    pub(crate) issues: Vec<Read>,
    pub(crate) next_page_token: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct Comments {
    pub(crate) comments: Vec<Comment>,
}

#[derive(Deserialize)]
pub(crate) struct Comment {
    id: String,
    author: Option<User>,
    #[serde(default)]
    body: Value,
    created: Timestamp,
}

impl Comment {
    pub(crate) fn read(self, me: Option<&str>) -> IssueComment {
        let is_own = me.is_some() && self.author.as_ref().map(|user| user.account_id.as_str()) == me;
        let author = self.author.map(|user| user.display_name).filter(|name| !name.is_empty());
        IssueComment {
            id: self.id,
            author: author.unwrap_or_else(|| "Jira".into()),
            is_own,
            text: read(&self.body),
            at_ms: self.created.as_millisecond(),
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct Transitions {
    transitions: Vec<Transition>,
}

#[derive(Deserialize)]
struct Transition {
    id: String,
    to: Status,
}

impl Transitions {
    pub(crate) fn states(self) -> Vec<(IssueState, (IssueState, String))> {
        let state = |one: Transition| {
            let state = IssueState::from(one.to);
            (state.clone(), (state, one.id))
        };
        self.transitions.into_iter().map(state).collect()
    }
}

#[derive(Deserialize)]
pub(crate) struct Sent {
    pub(crate) id: String,
}
