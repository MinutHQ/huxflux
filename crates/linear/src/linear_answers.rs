//! What Linear answers, in the words of the standard.

use huxflux_tasks::Progress;
use huxflux_trackers::{Issue, IssueComment, IssueState, Page, Person, TrackerError, TrackerErrorKind};
use jiff::Timestamp;
use serde::Deserialize;

#[derive(Deserialize)]
pub(crate) struct Reply<T> {
    pub(crate) data: Option<T>,
    #[serde(default)]
    pub(crate) errors: Vec<Problem>,
}

#[derive(Deserialize)]
pub(crate) struct Problem {
    message: String,
    #[serde(default)]
    extensions: Extensions,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Extensions {
    #[serde(rename = "type")]
    kind: Option<String>,
    code: Option<String>,
    user_presentable_message: Option<String>,
}

impl Problem {
    pub(crate) fn error(&self, until_ms: Option<i64>) -> TrackerError {
        let letters = |text: &Option<String>| {
            let letters = text.iter().flat_map(|text| text.chars()).filter(|letter| letter.is_alphabetic());
            letters.collect::<String>().to_lowercase()
        };
        let named = |code: &str| match code {
            "ratelimited" => Some(TrackerErrorKind::RateLimited { until_ms }),
            "authenticationerror" => Some(TrackerErrorKind::NotSignedIn),
            "forbidden" | "featurenotaccessible" | "usagelimitexceeded" => Some(TrackerErrorKind::NotAllowed),
            "invalidinput" | "usererror" | "graphqlerror" => Some(TrackerErrorKind::Refused),
            _ => None,
        };
        let (kind, code) = (letters(&self.extensions.kind), letters(&self.extensions.code));
        let kind = named(&kind).or_else(|| named(&code)).unwrap_or(TrackerErrorKind::Unavailable);
        let text = self.extensions.user_presentable_message.as_ref().unwrap_or(&self.message);
        let text: String = text.chars().take(300).collect();
        TrackerError { kind, message: format!("Linear says: {text}") }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct List<T> {
    pub(crate) nodes: Vec<T>,
    page_info: Option<PageInfo>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageInfo {
    has_next_page: bool,
    end_cursor: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct User {
    id: String,
    display_name: String,
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

#[derive(Deserialize)]
struct Team {
    key: String,
    name: String,
}

#[derive(Deserialize)]
struct Only {
    id: String,
}

#[derive(Deserialize)]
pub(crate) struct State {
    name: String,
    #[serde(rename = "type")]
    kind: String,
}

impl From<State> for IssueState {
    fn from(state: State) -> Self {
        let progress = match state.kind.as_str() {
            "started" => Progress::Started,
            "completed" => Progress::Done,
            "canceled" | "duplicate" => Progress::Closed,
            _ => Progress::Open,
        };
        Self { name: state.name, progress }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Read {
    id: String,
    identifier: String,
    url: String,
    title: String,
    description: Option<String>,
    updated_at: String,
    #[serde(default)]
    priority: f64,
    #[serde(default)]
    priority_label: String,
    state: State,
    team: Team,
    project: Option<Named>,
    assignee: Option<Only>,
    labels: List<Named>,
    comments: List<Only>,
    trashed: Option<bool>,
}

impl Read {
    pub(crate) fn is_there(&self) -> bool {
        self.trashed != Some(true)
    }

    pub(crate) fn issue(self, me: Option<&str>) -> Issue {
        let newest = self.comments.nodes.into_iter().next().map(|comment| comment.id).unwrap_or_default();
        Issue {
            id: self.id,
            key: self.identifier,
            url: self.url,
            title: self.title,
            text: self.description.unwrap_or_default(),
            state: self.state.into(),
            // Zero stands for none.
            priority: Some(self.priority_label).filter(|name| self.priority > 0.0 && !name.is_empty()),
            labels: self.labels.nodes.into_iter().map(|label| label.name).collect(),
            projects: self
                .project
                .map(|one| one.name)
                .into_iter()
                .chain([self.team.key, self.team.name])
                .collect(),
            is_mine: me.is_some() && self.assignee.as_ref().map(|user| user.id.as_str()) == me,
            version: format!("{} {newest}", self.updated_at),
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct Viewer {
    viewer: User,
}

impl From<Viewer> for Person {
    fn from(Viewer { viewer }: Viewer) -> Self {
        Self { id: viewer.id, name: viewer.display_name }
    }
}

#[derive(Deserialize)]
pub(crate) struct Found {
    pub(crate) issues: List<Read>,
}

impl Found {
    pub(crate) fn page(self, me: Option<&str>) -> Page {
        let next = self.issues.page_info.filter(|info| info.has_next_page).and_then(|info| info.end_cursor);
        Page { issues: self.issues.nodes.into_iter().map(|read| read.issue(me)).collect(), next }
    }
}

#[derive(Deserialize)]
pub(crate) struct One<T> {
    pub(crate) issue: T,
}

#[derive(Deserialize)]
pub(crate) struct Commented {
    comments: List<Comment>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Comment {
    id: String,
    body: String,
    created_at: Timestamp,
    user: Option<User>,
    bot_actor: Option<Bot>,
    external_user: Option<Outsider>,
}

#[derive(Deserialize)]
struct Bot {
    name: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Outsider {
    display_name: String,
}

impl Commented {
    pub(crate) fn comments(self, me: Option<&str>) -> Vec<IssueComment> {
        self.comments.nodes.into_iter().map(|comment| comment.read(me)).collect()
    }
}

impl Comment {
    fn read(self, me: Option<&str>) -> IssueComment {
        let user = self.user.as_ref();
        let is_own = me.is_some() && self.bot_actor.is_none() && user.map(|user| user.id.as_str()) == me;
        let bot = self.bot_actor.and_then(|bot| bot.name);
        let outsider = self.external_user.map(|user| user.display_name);
        let author = bot.or(outsider).or_else(|| self.user.map(|user| user.display_name));
        IssueComment {
            id: self.id,
            author: author.unwrap_or_else(|| "Linear".into()),
            is_own,
            text: self.body,
            at_ms: self.created_at.as_millisecond(),
        }
    }
}

#[derive(Deserialize)]
pub(crate) struct WithTeam {
    team: WithStates,
}

#[derive(Deserialize)]
struct WithStates {
    states: List<TeamState>,
}

#[derive(Deserialize)]
struct TeamState {
    id: String,
    #[serde(flatten)]
    state: State,
    position: f64,
}

impl WithTeam {
    /// In the order in which they are to be preferred.
    pub(crate) fn states(self) -> Vec<(IssueState, String)> {
        let mut states = self.team.states.nodes;
        // Work that is ready is more than an idea, and closed isn't a duplicate.
        let rank = |state: &TeamState| match state.state.kind.as_str() {
            "backlog" | "duplicate" => 1,
            "triage" => 2,
            _ => 0,
        };
        states
            .sort_by(|one, other| rank(one).cmp(&rank(other)).then(one.position.total_cmp(&other.position)));
        states.into_iter().map(|option| (option.state.into(), option.id)).collect()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Moved {
    pub(crate) issue_update: MovedIssue,
}

#[derive(Deserialize)]
pub(crate) struct MovedIssue {
    pub(crate) success: bool,
    pub(crate) issue: Option<WithState>,
}

#[derive(Deserialize)]
pub(crate) struct WithState {
    pub(crate) state: State,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Sent {
    pub(crate) comment_create: SentComment,
}

#[derive(Deserialize)]
pub(crate) struct SentComment {
    pub(crate) success: bool,
    comment: Option<Only>,
}

impl SentComment {
    pub(crate) fn id(self) -> Option<String> {
        self.comment.map(|comment| comment.id)
    }
}
