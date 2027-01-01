use std::collections::BTreeSet;

use huxflux_agents::Question;
use huxflux_kernel::{AgentId, ProjectId, PullId, TaskId};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use crate::attention_answers::Answer;

/// Why something waits for the user, the most urgent first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = NeedKind)]
pub enum Kind {
    /// An agent asks for permission.
    Approval,
    /// An agent asks something.
    Question,
    /// A bot or a worker tagged the user in a chat.
    Mention,
    /// A bot and a worker wrote each other ten messages, and wait for the user.
    Talk,
    /// Another system asks whether it may start chats and work here. Show a form like the one for a new connection, and
    /// send it to `answer_at` with the code from the page in the user's browser. Strangers can ask too.
    Connect,
    /// An agent needs a password or key. Only the form for it takes one, never a message.
    Secret,
    /// A leader proposes a project or other limits.
    Proposal,
    /// Something needs the user to sign in again.
    SignIn,
    /// A harness has no usage left. Its agent can wait or use another one.
    UsageLimit,
    /// A project has used up its tokens.
    TokensUsedUp,
    /// A cloud sandbox stops within minutes, and its agents with it, unless the user gives it more time.
    SandboxEnds,
    /// This hub finds a sandbox that it doesn't know. It can hold work and cost money, so only the user deletes it.
    UnknownSandbox,
    /// An agent's turn failed, and nothing happened since.
    Failed,
    /// Only the user can let a task go on.
    Blocked,
    /// The hub can't tell in which repository a task belongs.
    Repository,
    /// Finished work waits for the user's review.
    Review,
    /// A task or project doesn't go on by itself, such as when its worker or leader was removed.
    Stuck,
    /// A pull request needs someone, and no worker takes care of it.
    PullRequest,
    /// Everything in a project is done. Only the user closes it.
    GoalReached,
}

impl Kind {
    pub const ALL: [Self; 19] = [
        Self::Approval,
        Self::Question,
        Self::Mention,
        Self::Talk,
        Self::Connect,
        Self::Secret,
        Self::Proposal,
        Self::SignIn,
        Self::UsageLimit,
        Self::TokensUsedUp,
        Self::SandboxEnds,
        Self::UnknownSandbox,
        Self::Failed,
        Self::Blocked,
        Self::Repository,
        Self::Review,
        Self::Stuck,
        Self::PullRequest,
        Self::GoalReached,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Approval => "approval",
            Self::Question => "question",
            Self::Mention => "mention",
            Self::Talk => "talk",
            Self::Connect => "connect",
            Self::Secret => "secret",
            Self::Proposal => "proposal",
            Self::TokensUsedUp => "tokens_used_up",
            Self::SignIn => "sign_in",
            Self::UsageLimit => "usage_limit",
            Self::SandboxEnds => "sandbox_ends",
            Self::UnknownSandbox => "unknown_sandbox",
            Self::Failed => "failed",
            Self::Blocked => "blocked",
            Self::Repository => "repository",
            Self::Review => "review",
            Self::Stuck => "stuck",
            Self::PullRequest => "pull_request",
            Self::GoalReached => "goal_reached",
        }
    }
}

/// Something that waits for the user.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Need {
    /// Stays the same for as long as it waits.
    pub key: String,
    pub kind: Kind,
    /// Since when it waits.
    pub since_ms: i64,
    /// Who or what needs the user.
    pub title: String,
    pub text: String,
    pub agent: Option<AgentId>,
    pub task: Option<TaskId>,
    pub project: Option<ProjectId>,
    pub pull: Option<PullId>,
    /// The name of the outside agent whose work this is.
    pub asked_by: Option<String>,
    /// Send the answer to this address. Without one, it can't be answered in the hub.
    pub answer_at: Option<String>,
    /// Send an empty request to this address to leave it as it is. A failure and a tag have one.
    pub dismiss_at: Option<String>,
    /// What the user can do here, the usual first. Empty if they have to do something elsewhere, such as on a computer.
    pub answers: Vec<Answer>,
}

impl Need {
    pub(crate) fn new(kind: Kind, key: String, title: impl Into<String>, text: impl Into<String>) -> Self {
        let (title, text) = (title.into(), text.into());
        Self {
            key,
            kind,
            since_ms: 0,
            title,
            text,
            agent: None,
            task: None,
            project: None,
            pull: None,
            asked_by: None,
            answer_at: None,
            dismiss_at: None,
            answers: Vec::new(),
        }
    }
}

/// The same order each time. Within a kind, the oldest comes first.
pub(crate) fn in_order(mut needs: Vec<Need>) -> Vec<Need> {
    needs.sort_by(|a, b| (a.kind, a.since_ms, &a.key).cmp(&(b.kind, b.since_ms, &b.key)));
    needs
}

/// What a harness asks, in one line. Its content has more, such as the choices.
pub(crate) fn asked(question: &Question) -> &str {
    let text = |path| question.content.pointer(path).and_then(Value::as_str);
    ["/message", "/tool_call/title", "/text"].into_iter().find_map(text).unwrap_or("It has a question.")
}

/// What clients are told when the list changes.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct Change {
    pub(crate) added: Vec<String>,
    pub(crate) removed: Vec<String>,
    pub(crate) count: usize,
}

/// `None` if both lists have the same. `before` is unknown after a start, and that counts as a change.
pub(crate) fn change(before: Option<&[Need]>, now: &[Need]) -> Option<Change> {
    if before == Some(now) {
        return None;
    }
    let keys = |needs: &[Need]| needs.iter().map(|need| need.key.clone()).collect::<BTreeSet<_>>();
    let (before, after) = (keys(before.unwrap_or_default()), keys(now));
    Some(Change {
        added: after.difference(&before).cloned().collect(),
        removed: before.difference(&after).cloned().collect(),
        count: now.len(),
    })
}

#[cfg(test)]
mod tests {
    use huxflux_kernel::{RequestId, TurnId};
    use serde_json::json;

    use super::*;

    fn need(kind: Kind, key: &str, text: &str) -> Need {
        Need::new(kind, key.into(), "", text)
    }

    #[test]
    fn urgent_things_come_first_and_then_the_oldest() {
        let mixed = [(Kind::Review, "a"), (Kind::Approval, "c"), (Kind::Approval, "b")];
        let sorted = in_order(mixed.map(|(kind, key)| need(kind, key, "")).into());
        assert_eq!(sorted.iter().map(|need| need.key.as_str()).collect::<Vec<_>>(), ["b", "c", "a"]);
    }

    #[test]
    fn a_kind_has_one_name() {
        for kind in Kind::ALL {
            assert_eq!(json!(kind), kind.as_str());
        }
    }

    #[test]
    fn every_kind_of_question_has_a_text() {
        for (content, expected) in [
            (json!({ "kind": "form", "message": "Which one?" }), "Which one?"),
            (json!({ "kind": "permission", "tool_call": { "title": "Run make" } }), "Run make"),
            (json!({ "kind": "permission", "tool_call": null }), "It has a question."),
        ] {
            let (id, turn) = (RequestId::generate(), TurnId::generate());
            assert_eq!(asked(&Question { id, turn, content, answer: None }), expected);
        }
    }

    #[test]
    fn a_change_says_what_came_and_went() {
        let (one, two) = (need(Kind::Failed, "1", ""), need(Kind::Failed, "2", ""));
        let (before, now) = ([one.clone()], [two]);
        let expected = Change { added: vec!["2".into()], removed: vec!["1".into()], count: 1 };
        assert_eq!(change(Some(&before), &now), Some(expected));
        assert_eq!(change(Some(&before), &before), None);
        assert!(change(None, &[]).is_some(), "a client may have missed something while the hub was off");
        let renamed = [need(Kind::Failed, "1", "other")];
        let expected = Change { added: vec![], removed: vec![], count: 1 };
        assert_eq!(change(Some(&before), &renamed), Some(expected));
    }
}
