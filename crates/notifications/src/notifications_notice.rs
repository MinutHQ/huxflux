//! What a device can be told, and how it is put together. Pure.

use huxflux_attention::{Kind, Need};
use huxflux_kernel::{AgentId, NotificationId, ProjectId, PullId, TaskId};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Push services pass on about 4,000 bytes, of which encryption needs some.
/// More doesn't fit into a push to a phone, once it is encrypted and turned into text.
pub const MAX_BYTES: usize = 2800;
const MAX_TITLE: usize = 120;
const MAX_TEXT: usize = 400;
/// The rest is counted, and an app can load the whole list.
const MAX_NOTICES: usize = 5;

/// Something that happened and that the user doesn't have to do anything about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
#[schema(as = NotificationNews)]
pub enum News {
    /// An agent finished its turn and has nothing else to do.
    Finished,
    /// Work on a task didn't pass its gates. The worker continues by itself.
    CheckFailed,
    /// A part of Huxflux ended unexpectedly. The report is in the app.
    Crashed,
    /// The hub has been off or offline for a while. Only a relay can notice that, and not every way can tell it.
    Away,
}

/// What a notification is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(untagged)]
#[schema(as = NotificationTopic)]
pub enum Topic {
    Need(Kind),
    News(News),
}

impl Topic {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Need(kind) => kind.as_str(),
            Self::News(News::Finished) => "finished",
            Self::News(News::CheckFailed) => "check_failed",
            Self::News(News::Crashed) => "crashed",
            Self::News(News::Away) => "away",
        }
    }

    pub(crate) fn parse(text: &str) -> Option<Self> {
        let needs = Kind::ALL.into_iter().map(Self::Need);
        let news = [News::Finished, News::CheckFailed, News::Crashed, News::Away].map(Self::News);
        let mut all = needs.chain(news);
        all.find(|topic| topic.as_str() == text)
    }

    /// Whether the user has seen it once the chat with the agent is read. The rest is about something else, such as a
    /// task or a pull request.
    pub(crate) const fn is_in_chat(self) -> bool {
        matches!(
            self,
            Self::Need(
                Kind::Approval
                    | Kind::Question
                    | Kind::Mention
                    | Kind::Talk
                    | Kind::UsageLimit
                    | Kind::Failed
            ) | Self::News(News::Finished)
        )
    }

    /// Unless the user chose something else. Strangers can ask to connect, and can't make a phone ring. Many computers
    /// sleep each night.
    pub(crate) const fn is_wanted(self) -> bool {
        !matches!(self, Self::News(News::CheckFailed | News::Away) | Self::Need(Kind::Connect))
    }
}

/// One thing that a device is told.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Notice {
    /// The same as in "Needs you".
    pub key: String,
    pub kind: Topic,
    pub title: String,
    pub text: String,
    pub agent: Option<AgentId>,
    pub task: Option<TaskId>,
    pub project: Option<ProjectId>,
    pub pull: Option<PullId>,
    /// The name of the outside agent whose work this is.
    pub asked_by: Option<String>,
    pub answer_at: Option<String>,
}

impl From<Need> for Notice {
    fn from(need: Need) -> Self {
        let Need { key, kind, title, text, agent, task, project, pull, asked_by, answer_at, .. } = need;
        Self { key, kind: Topic::Need(kind), title, text, agent, task, project, pull, asked_by, answer_at }
    }
}

impl Notice {
    /// Without paths, names of projects or anything from a log, because it can pass through other servers.
    pub(crate) fn crashed(key: String, title: String, text: String) -> Self {
        Self::plain(News::Crashed, key, title, text)
    }

    pub(crate) fn away(key: String, title: String, text: String) -> Self {
        Self::plain(News::Away, key, title, text)
    }

    fn plain(news: News, key: String, title: String, text: String) -> Self {
        let kind = Topic::News(news);
        let (agent, task, project, pull, asked_by, answer_at) = Default::default();
        Self { key, kind, title, text, agent, task, project, pull, asked_by, answer_at }
    }
}

/// What is sent, as JSON.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Content {
    /// Replaces a notification with the same ID.
    Show { id: NotificationId, title: String, text: String, count: usize, notices: Vec<Notice> },
    /// Everything it was about is solved, so the device removes it.
    TakeBack { id: NotificationId },
}

impl Content {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Several notices become one notification. `None` if there is nothing to say.
    pub(crate) fn show(id: NotificationId, mut notices: Vec<Notice>) -> Option<Self> {
        for notice in &mut notices {
            clip(&mut notice.title, MAX_TITLE);
            clip(&mut notice.text, MAX_TEXT);
        }
        let count = notices.len();
        let first = notices.first()?;
        let (title, text) = if count == 1 {
            (first.title.clone(), first.text.clone())
        } else {
            let needs_user = notices.iter().any(|notice| matches!(notice.kind, Topic::Need(_)));
            let title = if needs_user { "things need you" } else { "updates" };
            let mut names: Vec<_> = notices.iter().map(|notice| notice.title.as_str()).collect();
            names.dedup();
            let mut text = names.join(", ");
            clip(&mut text, MAX_TEXT);
            (format!("{count} {title}"), text)
        };
        notices.truncate(MAX_NOTICES);
        let mut content = Self::Show { id, title, text, count, notices };
        while content.to_json().len() > MAX_BYTES && content.drop_last() {}
        Some(content)
    }

    fn drop_last(&mut self) -> bool {
        match self {
            Self::Show { notices, .. } => notices.pop().is_some(),
            Self::TakeBack { .. } => false,
        }
    }

    pub(crate) fn test(id: NotificationId) -> Self {
        let (title, text) = ("Huxflux".into(), "Notifications work on this device.".into());
        Self::Show { id, title, text, count: 0, notices: Vec::new() }
    }
}

fn clip(text: &mut String, bytes: usize) {
    if text.len() > bytes {
        text.truncate(text.floor_char_boundary(bytes));
        text.push('…');
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn notice(kind: Topic, title: &str, text: &str) -> Notice {
        let (title, text) = (title.into(), text.into());
        let (agent, task, project) = (Some(AgentId::generate()), Some(TaskId::generate()), None);
        Notice {
            key: "k".into(),
            kind,
            title,
            text,
            agent,
            task,
            project,
            pull: None,
            asked_by: None,
            answer_at: None,
        }
    }

    #[test]
    fn a_topic_has_one_name() {
        for name in ["approval", "pull_request", "finished", "check_failed"] {
            let topic = Topic::parse(name).unwrap();
            assert_eq!((topic.as_str(), json!(topic)), (name, json!(name)));
            assert_eq!(serde_json::from_value::<Topic>(json!(name)).unwrap(), topic);
        }
        assert_eq!(Topic::parse("other"), None);
    }

    #[test]
    fn strangers_make_no_phone_ring() {
        for (topic, expected) in
            [("connect", false), ("check_failed", false), ("away", false), ("question", true)]
        {
            assert_eq!(Topic::parse(topic).unwrap().is_wanted(), expected, "{topic}");
        }
    }

    #[test]
    fn one_notice_speaks_for_itself_and_several_are_counted() {
        let id = NotificationId::generate();
        let question = |title| notice(Topic::Need(Kind::Question), title, "Which one?");
        let finished = notice(Topic::News(News::Finished), "cid", "Done");
        let shown = |notices| match Content::show(id, notices) {
            Some(Content::Show { title, text, count, .. }) => (title, text, count),
            other => panic!("{other:?}"),
        };
        assert_eq!(shown(vec![question("ann")]), ("ann".into(), "Which one?".into(), 1));
        let several = vec![question("ann"), question("ann"), question("bob")];
        assert_eq!(shown(several), ("3 things need you".into(), "ann, bob".into(), 3));
        assert_eq!(shown(vec![finished.clone(), finished]), ("2 updates".into(), "cid".into(), 2));
        assert_eq!(Content::show(id, vec![]), None);
    }

    #[test]
    fn a_notification_always_fits_through_a_push_service() {
        for text in ["é".repeat(5000), "\"\u{1}".repeat(5000)] {
            let notices = vec![notice(Topic::Need(Kind::Question), &text, &text); 20];
            let content = Content::show(NotificationId::generate(), notices).unwrap();
            assert!(content.to_json().len() <= MAX_BYTES, "{}", content.to_json().len());
        }
    }
}
