use huxflux_kernel::{ClientId, DeviceId, NotificationId};
use huxflux_policy::Scope;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use crate::{
    notifications_notice::{Notice, Topic},
    notifications_quiet::QuietHours,
    notifications_way::WayInfo,
};

/// What happens in this time becomes one notification. It also gives the user time to answer in an open app.
pub(crate) const TOGETHER_MS: i64 = 5000;
pub(crate) const MAX_ATTEMPTS: u32 = 8;
const FIRST_WAIT_MS: i64 = 5000;
const LONGEST_WAIT_MS: i64 = 30 * 60 * 1000;
/// What a push service asks for is followed only up to this.
const LONGEST_ASKED_WAIT_MS: i64 = 6 * 60 * 60 * 1000;

/// Somewhere that notifications are sent to. Its address is never shown, because it works like a password.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = NotificationDevice)]
pub struct Device {
    pub id: DeviceId,
    /// The app that added itself. When its access is taken back, it gets nothing more.
    pub client: Option<ClientId>,
    pub name: String,
    pub way: String,
    pub can_take_back: bool,
    /// Why the last notification didn't arrive.
    pub problem: Option<String>,
    pub added_at_ms: i64,
}

#[derive(Clone, Debug, Deserialize, ToSchema)]
#[schema(as = NewNotificationDevice)]
pub struct NewDevice {
    pub name: String,
    /// The name of a way to send, such as `web_push`.
    pub way: String,
    /// For `web_push`, the browser's subscription. For `webhook`, an object with a `url`.
    pub address: Value,
    /// Whether it may get messages that only remove a notification. Some browsers don't allow those.
    #[serde(default)]
    pub can_take_back: bool,
}

/// Whether the user wants to hear about something.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[schema(as = NotificationChoice)]
pub struct Choice {
    /// Everything, one project or one agent. The closest one counts.
    pub scope: Scope,
    /// Without one, it is about all kinds that have no choice of their own.
    pub kind: Option<Topic>,
    pub wanted: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = Notifications)]
pub struct Overview {
    pub ways: Vec<WayInfo>,
    pub devices: Vec<Device>,
    pub choices: Vec<Choice>,
    pub quiet_hours: Option<QuietHours>,
}

pub(crate) fn is_wanted(choices: &[Choice], notice: &Notice) -> bool {
    let scopes = [notice.agent.map(Scope::Agent), notice.project.map(Scope::Project), Some(Scope::Default)];
    let choice = scopes.into_iter().flatten().find_map(|scope| {
        let of = |kind| choices.iter().find(|choice| choice.scope == scope && choice.kind == kind);
        of(Some(notice.kind)).or_else(|| of(None))
    });
    choice.map_or(notice.kind.is_wanted(), |choice| choice.wanted)
}

/// Longer after each failure. A time that was asked for is respected.
pub(crate) fn next_attempt(attempts: u32, asked_ms: Option<i64>) -> i64 {
    let own = FIRST_WAIT_MS.saturating_mul(4_i64.saturating_pow(attempts.saturating_sub(1)));
    own.min(LONGEST_WAIT_MS).max(asked_ms.unwrap_or(0).min(LONGEST_ASKED_WAIT_MS))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MessageState {
    Planned,
    /// Left the hub, or the hub ended before it knew. It is not sent again, so nothing arrives twice.
    Sending,
    Sent,
    /// Everything it was about is solved.
    TakingBack,
}

impl MessageState {
    pub(crate) const ALL: [Self; 4] = [Self::Planned, Self::Sending, Self::Sent, Self::TakingBack];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Sending => "sending",
            Self::Sent => "sent",
            Self::TakingBack => "taking_back",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Message {
    pub(crate) id: NotificationId,
    pub(crate) device: DeviceId,
    pub(crate) state: MessageState,
    pub(crate) due_at_ms: i64,
    pub(crate) attempts: u32,
}

#[cfg(test)]
mod tests {
    use huxflux_attention::Kind;
    use huxflux_kernel::{AgentId, ProjectId};

    use super::*;
    use crate::notifications_notice::News;

    #[test]
    fn the_closest_choice_counts() {
        let (agent, project) = (AgentId::generate(), ProjectId::generate());
        let question = Topic::Need(Kind::Question);
        let notice = |kind| Notice {
            key: String::new(),
            kind,
            title: String::new(),
            text: String::new(),
            agent: Some(agent),
            task: None,
            project: Some(project),
            pull: None,
            asked_by: None,
            answer_at: None,
        };
        let mut choices = Vec::new();
        assert!(is_wanted(&choices, &notice(question)));
        assert!(!is_wanted(&choices, &notice(Topic::News(News::CheckFailed))));
        for (scope, kind, wanted, expected) in [
            (Scope::Default, None, false, false),
            (Scope::Default, Some(question), true, true),
            (Scope::Project(project), None, false, false),
            (Scope::Agent(AgentId::generate()), None, true, false),
            (Scope::Agent(agent), Some(Topic::Need(Kind::Failed)), true, false),
            (Scope::Agent(agent), Some(question), true, true),
        ] {
            choices.push(Choice { scope, kind, wanted });
            assert_eq!(is_wanted(&choices, &notice(question)), expected, "{:?}", choices.last());
        }
    }

    #[test]
    fn a_device_that_fails_is_tried_less_and_less() {
        let waits: Vec<_> = (1..8).map(|attempts| next_attempt(attempts, None) / 1000).collect();
        assert_eq!(waits, [5, 20, 80, 320, 1280, 1800, 1800]);
        assert_eq!(next_attempt(1, Some(60_000)), 60_000);
        assert_eq!(next_attempt(3, Some(1)), 80_000);
        assert_eq!(next_attempt(1, Some(i64::MAX)), LONGEST_ASKED_WAIT_MS);
    }
}
