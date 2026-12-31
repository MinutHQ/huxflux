//! Who may do what, and when. Pure: no database, clock or async.

use huxflux_kernel::{AgentId, ConnectionId, EntryId, Error, GrantId, ProjectId, RequestId, Result};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::policy_levels::{Action, Level, text_enum};

text_enum! {
    RequestState {
        Waiting = "waiting",
        Approved = "approved",
        Declined = "declined",
        /// The answer was used, or is no longer needed.
        Closed = "closed",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Subject {
    pub agent: AgentId,
    pub project: Option<ProjectId>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caller {
    User,
    Agent(Subject),
    /// An agent system outside Huxflux, with its own key and rights. It is never the user.
    Outside(ConnectionId),
}

impl Caller {
    pub fn require_user(self) -> Result<()> {
        match self {
            Self::User => Ok(()),
            Self::Agent(_) | Self::Outside(_) => {
                Err(Error::denied("user_only", "Only the user can do this."))
            }
        }
    }

    pub fn name(self) -> String {
        match self {
            Self::User => "user".into(),
            Self::Agent(subject) => subject.agent.to_string(),
            Self::Outside(id) => id.to_string(),
        }
    }
}

/// How freely one action may be done, as seen from a scope.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Setting {
    pub action: Action,
    /// What applies there.
    pub level: Level,
    /// What was chosen for exactly this scope, if anything.
    pub set: Option<Level>,
}

/// Only the user's own words can give permission.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Author {
    User,
    Agent,
    OutsideAgent,
    Artifact,
    Event,
}

/// Read from the hub's own records, never from what the agent claims.
#[derive(Clone, Copy, Debug)]
pub struct Evidence {
    pub message: EntryId,
    pub author: Author,
    pub sent_to: Subject,
    pub sent_at: Timestamp,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Terms {
    /// Gates that must have passed, such as `tests`.
    #[serde(default)]
    pub gates: Vec<String>,
    #[serde(default)]
    pub once: bool,
    /// Unix time in milliseconds. Without it, the grant lasts until it is taken back.
    #[serde(default)]
    pub expires_at_ms: Option<i64>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Grant {
    pub id: GrantId,
    pub agent: AgentId,
    pub project: Option<ProjectId>,
    pub action: Action,
    pub message: EntryId,
    #[serde(flatten)]
    pub terms: Terms,
    pub created_at_ms: i64,
    pub ended_at_ms: Option<i64>,
}

impl Grant {
    pub(crate) fn is_active(&self, now: Timestamp) -> bool {
        self.ended_at_ms.is_none() && self.terms.expires_at_ms.is_none_or(|end| now.as_millisecond() < end)
    }

    fn missing_gates(&self, passed: &[String]) -> Vec<String> {
        self.terms.gates.iter().filter(|gate| !passed.contains(gate)).cloned().collect()
    }
}

pub(crate) fn check_evidence(
    subject: Subject,
    level: Level,
    evidence: &Evidence,
    terms: &Terms,
    last_taken_back: Option<Timestamp>,
    now: Timestamp,
) -> Result<()> {
    match level {
        Level::IfTold => {}
        Level::Always => return Err(Error::conflict("grant_not_needed", "This is already allowed.")),
        Level::Ask | Level::Never => {
            return Err(Error::denied(
                "grant_not_allowed",
                "The policy doesn't let conversation allow this.",
            ));
        }
    }
    if evidence.author != Author::User {
        return Err(Error::denied("not_from_user", "Only a message from the user can give permission."));
    }
    let to_agent = evidence.sent_to.agent == subject.agent;
    let in_project = subject.project.is_some() && evidence.sent_to.project == subject.project;
    if !to_agent && !in_project {
        return Err(Error::denied(
            "message_elsewhere",
            "That message was not sent to this agent or project.",
        ));
    }
    if last_taken_back.is_some_and(|taken| evidence.sent_at <= taken) {
        return Err(Error::denied(
            "permission_taken_back",
            "This permission was taken back after that message. The user has to give it again.",
        ));
    }
    if terms.expires_at_ms.is_some_and(|end| end <= now.as_millisecond()) {
        return Err(Error::invalid("already_expired", "The grant would already have ended."));
    }
    Ok(())
}

#[derive(Clone, Debug)]
pub struct Attempt {
    pub action: Action,
    /// Exactly what it is about, such as a pull request and its commit. An approval covers only this.
    pub target: String,
    pub summary: String,
    pub passed_gates: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Request {
    pub id: RequestId,
    pub agent: AgentId,
    pub project: Option<ProjectId>,
    pub action: Action,
    pub target: String,
    pub summary: String,
    pub state: RequestState,
    pub created_at_ms: i64,
    /// The number of the event that announced it.
    pub seq: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum Answer {
    Approve,
    Decline,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use]
pub enum Decision {
    Allowed,
    Denied,
    /// The user said no to exactly this.
    Declined,
    WaitingForGates(Vec<String>),
    WaitingForUser(RequestId),
}

/// The result of an action that may need permission. A question to the user is saved, so this isn't an error.
#[derive(Clone, Debug, PartialEq, Eq)]
#[must_use]
pub enum Attempted<T> {
    Done(T),
    NotAllowed(Decision),
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Verdict<'a> {
    Allowed { by: Option<&'a Grant> },
    Denied,
    Declined,
    WaitForGates(Vec<String>),
    AskUser,
}

/// `grants` are this agent's for this action, in the project it is working in.
pub(crate) fn decide<'a>(
    level: Level,
    request: Option<RequestState>,
    grants: &'a [Grant],
    passed_gates: &[String],
    now: Timestamp,
) -> Verdict<'a> {
    match (level, request) {
        (Level::Never, _) => return Verdict::Denied,
        // What the user said about exactly this goes before anything general.
        (_, Some(RequestState::Declined)) => return Verdict::Declined,
        (Level::Always, _) | (_, Some(RequestState::Approved)) => return Verdict::Allowed { by: None },
        (Level::Ask, _) => return Verdict::AskUser,
        (Level::IfTold, _) => {}
    }
    let closest = grants
        .iter()
        .filter(|grant| grant.is_active(now))
        .map(|grant| (grant.missing_gates(passed_gates), grant))
        // Of grants that fit equally well, a lasting one goes first so that a single use isn't wasted.
        .min_by_key(|(missing, grant)| (missing.len(), grant.terms.once));
    match closest {
        None => Verdict::AskUser,
        Some((missing, grant)) if missing.is_empty() => Verdict::Allowed { by: Some(grant) },
        Some((missing, _)) => Verdict::WaitForGates(missing),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Timestamp = Timestamp::constant(1_000, 0);

    fn subject() -> Subject {
        Subject { agent: AgentId::generate(), project: Some(ProjectId::generate()) }
    }

    fn terms() -> Terms {
        Terms { gates: vec![], once: false, expires_at_ms: None }
    }

    fn grant(terms: Terms) -> Grant {
        let Subject { agent, project } = subject();
        let (id, message) = (GrantId::generate(), EntryId::generate());
        let action = Action::MergeMain;
        Grant { id, agent, project, action, message, terms, created_at_ms: 0, ended_at_ms: None }
    }

    #[test]
    fn every_level_and_answer_has_the_right_result() {
        use RequestState::{Approved, Closed, Declined, Waiting};
        let lasting = [grant(terms())];
        let allowed = Verdict::Allowed { by: None };
        let by_grant = Verdict::Allowed { by: lasting.first() };
        for (state, never, ask, if_told, always) in [
            (None, Verdict::Denied, Verdict::AskUser, &by_grant, &allowed),
            (Some(Waiting), Verdict::Denied, Verdict::AskUser, &by_grant, &allowed),
            (Some(Closed), Verdict::Denied, Verdict::AskUser, &by_grant, &allowed),
            (Some(Approved), Verdict::Denied, Verdict::Allowed { by: None }, &allowed, &allowed),
            (Some(Declined), Verdict::Denied, Verdict::Declined, &Verdict::Declined, &Verdict::Declined),
        ] {
            let decide = |level| decide(level, state, &lasting, &[], NOW);
            assert_eq!(decide(Level::Never), never, "{state:?}");
            assert_eq!(decide(Level::Ask), ask, "{state:?}");
            assert_eq!(&decide(Level::IfTold), if_told, "{state:?}");
            assert_eq!(&decide(Level::Always), always, "{state:?}");
        }
    }

    #[test]
    fn a_grant_waits_for_its_gates_and_ends_on_time() {
        let decide = |grant: Grant, passed: &[&str], now| {
            let passed: Vec<String> = passed.iter().map(ToString::to_string).collect();
            match decide(Level::IfTold, None, &[grant], &passed, now) {
                Verdict::Allowed { .. } => Ok(()),
                Verdict::WaitForGates(missing) => Err(missing),
                _ => Err(vec![]),
            }
        };
        let gated = grant(Terms { gates: vec!["tests".into(), "review".into()], ..terms() });
        assert_eq!(decide(gated.clone(), &["review"], NOW), Err(vec!["tests".into()]));
        assert_eq!(decide(gated, &["tests", "review"], NOW), Ok(()));

        let until = grant(Terms { expires_at_ms: Some(NOW.as_millisecond() + 1), ..terms() });
        assert_eq!(decide(until.clone(), &[], NOW), Ok(()));
        assert_eq!(decide(until.clone(), &[], Timestamp::constant(1_001, 0)), Err(vec![]));
        assert_eq!(decide(Grant { ended_at_ms: Some(0), ..until }, &[], NOW), Err(vec![]));
    }

    #[test]
    fn a_lasting_grant_is_used_before_a_single_use() {
        let grants = [grant(Terms { once: true, ..terms() }), grant(terms())];
        assert_eq!(decide(Level::IfTold, None, &grants, &[], NOW), Verdict::Allowed { by: grants.get(1) });
    }

    #[test]
    fn only_the_users_own_recent_words_in_the_right_place_count() {
        let me = subject();
        let good = Evidence { message: EntryId::generate(), author: Author::User, sent_to: me, sent_at: NOW };
        let check = |evidence: Evidence, level, taken: Option<Timestamp>| {
            check_evidence(me, level, &evidence, &terms(), taken, NOW).map_err(|error| error.code())
        };
        assert_eq!(check(good, Level::IfTold, None), Ok(()));
        assert_eq!(check(good, Level::Always, None), Err("grant_not_needed"));
        assert_eq!(check(good, Level::Ask, None), Err("grant_not_allowed"));
        assert_eq!(check(good, Level::Never, None), Err("grant_not_allowed"));
        for author in [Author::Agent, Author::OutsideAgent, Author::Artifact, Author::Event] {
            assert_eq!(check(Evidence { author, ..good }, Level::IfTold, None), Err("not_from_user"));
        }
        let same_project = Subject { agent: AgentId::generate(), ..me };
        assert_eq!(check(Evidence { sent_to: same_project, ..good }, Level::IfTold, None), Ok(()));
        assert_eq!(
            check(Evidence { sent_to: subject(), ..good }, Level::IfTold, None),
            Err("message_elsewhere")
        );
        assert_eq!(check(good, Level::IfTold, Some(NOW)), Err("permission_taken_back"));
        assert_eq!(check(good, Level::IfTold, Some(Timestamp::constant(999, 0))), Ok(()));
    }

    #[test]
    fn two_agents_without_a_project_are_not_in_the_same_one() {
        let alone = || Subject { agent: AgentId::generate(), project: None };
        let evidence =
            Evidence { message: EntryId::generate(), author: Author::User, sent_to: alone(), sent_at: NOW };
        let result = check_evidence(alone(), Level::IfTold, &evidence, &terms(), None, NOW);
        assert_eq!(result.unwrap_err().code(), "message_elsewhere");
    }
}
