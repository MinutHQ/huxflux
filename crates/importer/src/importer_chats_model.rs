//! Chats that the user had with a harness outside of this hub, such as in a terminal.

use huxflux_agents::{EarlierMessage, EarlierTurn, Happened};
use huxflux_kernel::{Account, AgentId, Error, ImportId, MachineId, RepositoryId, Result};
use huxflux_protocol::{ChatEntry, ChatRepository};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::importer_talk::BEGINS;

/// In one request. More can follow at once.
const MOST: usize = 200;
/// In characters, as for every agent.
const LONGEST_NAME: usize = 100;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct WhichChats {
    /// The harness that has them, such as `claude` or `codex`.
    pub harness: String,
    /// Without one, the login that is there already.
    #[serde(default)]
    #[param(value_type = Option<String>)]
    pub account: Account,
    /// `next` of the page before.
    pub after: Option<String>,
    /// Only chats with all of these words in their title or folder. Each answer has what was found so far, which can be
    /// nothing. Go on with `next` until it is missing.
    pub text: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct SavedChats {
    /// In the order of the harness, usually the newest first.
    pub chats: Vec<SavedChat>,
    /// Pass it as `after` to get more. Missing at the end.
    pub next: Option<String>,
}

/// A chat that a harness has saved on a machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct SavedChat {
    /// The harness's own name for it.
    pub session: String,
    /// What the harness calls it, often the first words of the user.
    pub title: Option<String>,
    /// Where the agent worked.
    pub folder: String,
    pub has_folder: bool,
    pub changed_at_ms: Option<i64>,
    /// Missing if the folder is gone or has no repository.
    pub repository: Option<ChatRepository>,
    /// That repository, if this hub has it. Otherwise it is added together with the chat.
    pub repository_id: Option<RepositoryId>,
    /// It can go on in its own folder with everything that the harness knows of it.
    pub can_stay: bool,
    /// The chat is here already, as this agent.
    pub agent: Option<AgentId>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, ToSchema)]
#[schema(as = ChatsToImport)]
pub struct NewChats {
    pub machine: MachineId,
    pub harness: String,
    #[serde(default)]
    pub account: Account,
    /// One from an earlier answer, for more chats that belong together with its own. Without it, a new one begins.
    pub import: Option<ImportId>,
    /// Up to 200. Those that are here already or wait for their turn are left as they are.
    pub chats: Vec<PickedChat>,
}

/// One from the list, with the values that it has there.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, ToSchema)]
pub struct PickedChat {
    pub session: String,
    pub folder: String,
    pub title: Option<String>,
    pub changed_at_ms: Option<i64>,
    /// Go on in its own folder, if that is still possible when it is imported. Otherwise it gets a new folder and a new
    /// branch with its next message, and its agent is told everything that was said.
    #[serde(default)]
    pub stay: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ChatState {
    /// For its turn, or for its machine to connect.
    Waiting,
    Done,
    /// Nothing of it was imported. Ask again to try again.
    Failed,
}

impl ChatState {
    pub(crate) const ALL: [Self; 3] = [Self::Waiting, Self::Done, Self::Failed];

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Waiting => "waiting",
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }
}

/// A chat that the user picked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct ImportedChat {
    /// Those that were picked together have the same. Missing for one that came with the earlier version of Huxflux.
    pub import: Option<ImportId>,
    /// The newest has the largest. For `before`.
    pub position: u64,
    pub machine: MachineId,
    pub harness: String,
    pub account: Account,
    pub session: String,
    pub title: Option<String>,
    pub folder: String,
    pub changed_at_ms: Option<i64>,
    /// Whether the user wanted it to go on in its own folder. To try it again, send this and the rest as it is here.
    pub stay: bool,
    pub state: ChatState,
    /// Why it failed.
    pub problem: Option<String>,
    /// Which problem that is, such as `sign_in_required`.
    pub code: Option<String>,
    /// Whether it failed in a way that another try can change.
    pub can_try_again: bool,
    /// Missing until it is done. It can be deleted by now.
    pub agent: Option<AgentId>,
    pub asked_at_ms: i64,
}

/// Chats that the user picked together, and how far they are. Without those that were left out.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct ChatImport {
    pub id: ImportId,
    /// Of the first one.
    pub asked_at_ms: i64,
    pub waiting: u32,
    pub done: u32,
    pub failed: u32,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct WhichImported {
    /// Only those that were picked together.
    pub import: Option<ImportId>,
    pub state: Option<ChatState>,
    /// Only older ones: the smallest `position` that you have.
    pub before: Option<u64>,
    /// At most 500, which is also what you get without it.
    pub limit: Option<u32>,
}

/// Needs the import, the chat or both.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct LeftOutChats {
    /// All of this import.
    pub import: Option<ImportId>,
    /// Only those that wait, or only those that failed.
    pub state: Option<ChatState>,
    /// Only this one. It needs the `harness` too.
    pub session: Option<String>,
    pub harness: Option<String>,
}

pub(crate) fn check_picked(chats: &[PickedChat]) -> Result<()> {
    if chats.is_empty() || chats.len() > MOST {
        return Err(Error::invalid("invalid_chats", format!("Pick 1 to {MOST} chats at once.")));
    }
    if chats.iter().any(|one| one.session.trim().is_empty() || one.folder.trim().is_empty()) {
        return Err(Error::invalid("invalid_chats", "Each chat needs its session and its folder."));
    }
    Ok(())
}

/// Nobody knows when something in it was said, so all of it has one time. That is the chat's last change.
pub(crate) fn turns_of(said: Vec<ChatEntry>, at_ms: i64) -> Vec<EarlierTurn> {
    let begin = |text, sender| EarlierTurn {
        message: EarlierMessage { text, sender, sent_at_ms: at_ms },
        happened: Vec::new(),
    };
    let mut turns: Vec<EarlierTurn> = Vec::new();
    for entry in said {
        match entry {
            ChatEntry::User { text } => turns.push(begin(text, None)),
            ChatEntry::Agent { kind, content } => {
                if turns.is_empty() {
                    turns.push(begin(BEGINS.into(), Some("system".into())));
                }
                if let Some(turn) = turns.last_mut() {
                    turn.happened.push(Happened::Entry { kind, content });
                }
            }
        }
    }
    turns
}

/// Without a title, the first words of the user say best what it is about.
pub(crate) fn name_of(title: Option<&str>, turns: &[EarlierTurn]) -> String {
    let asked = turns.iter().filter(|turn| turn.message.sender.is_none());
    let words = title.into_iter().chain(asked.map(|turn| turn.message.text.as_str()));
    let mut lines = words.filter_map(|text| text.lines().find(|line| !line.trim().is_empty()));
    let line = lines.next().unwrap_or("Imported chat");
    let visible: String = line.chars().map(|letter| if letter.is_control() { ' ' } else { letter }).collect();
    let name = visible.trim();
    if name.chars().count() <= LONGEST_NAME {
        return name.to_owned();
    }
    let begin: String = name.chars().take(LONGEST_NAME - 1).collect();
    format!("{}…", begin.trim_end())
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn user(text: &str) -> ChatEntry {
        ChatEntry::User { text: text.into() }
    }

    #[test]
    fn each_message_of_the_user_begins_a_turn() {
        let content = json!({ "text": "Hello" });
        let agent = || ChatEntry::Agent { kind: "text".into(), content: content.clone() };
        let turns = turns_of(vec![agent(), user("a"), agent(), agent(), user("b")], 7);
        let shown: Vec<_> = turns
            .iter()
            .map(|turn| (turn.message.text.as_str(), turn.message.sender.as_deref(), turn.happened.len()))
            .collect();
        assert_eq!(shown, [(BEGINS, Some("system"), 1), ("a", None, 2), ("b", None, 0)]);
        assert!(turns.iter().all(|turn| turn.message.sent_at_ms == 7));
        assert_eq!(turns_of(Vec::new(), 7), []);
    }

    #[test]
    fn a_name_is_one_line_that_fits() {
        let turns = turns_of(vec![user("\n Fix the\tlogin \nplease")], 0);
        assert_eq!(name_of(Some("Title"), &turns), "Title");
        assert_eq!(name_of(Some(" \n"), &turns), "Fix the login");
        assert_eq!(name_of(None, &[]), "Imported chat");
        let long = name_of(Some(&"ä".repeat(101)), &[]);
        assert_eq!((long.chars().count(), long.ends_with("ä…")), (100, true));
        assert_eq!(name_of(Some(&"ä".repeat(100)), &[]), "ä".repeat(100));
    }

    #[test]
    fn only_whole_chats_can_be_picked_and_not_too_many() {
        let one = |session: &str, folder: &str| PickedChat {
            session: session.into(),
            folder: folder.into(),
            title: None,
            changed_at_ms: None,
            stay: false,
        };
        assert!(check_picked(&[one("a", "/a")]).is_ok());
        for wrong in [vec![], vec![one("", "/a")], vec![one("a", " ")], vec![one("a", "/a"); MOST + 1]] {
            assert_eq!(check_picked(&wrong).unwrap_err().code(), "invalid_chats");
        }
    }
}
