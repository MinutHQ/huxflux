//! Chats that a harness has saved on a machine and that don't belong to the hub.

use huxflux_kernel::Account;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

/// Fails with `not_supported` if the harness can't show them, and with `sign_in_required` if it wants a login for that.
pub const LIST_CHATS: &str = "list_chats";
/// Fails with `session_lost` if the chat is gone.
pub const READ_CHAT: &str = "read_chat";

/// Content of `list_chats`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListChats {
    pub harness: String,
    #[serde(default)]
    pub account: Account,
    /// `next` of the list before.
    pub after: Option<String>,
    /// Only those with all of these words. An older runner sends the others too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

/// Whether a chat has all of these words in its title or folder, in any order.
pub fn has_words(text: &str, title: Option<&str>, folder: &str) -> bool {
    let all = format!("{}\n{folder}", title.unwrap_or_default()).to_lowercase();
    text.to_lowercase().split_whitespace().all(|word| all.contains(word))
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatList {
    /// In the order of the harness, usually the newest first. Without those in the folders of the runner.
    pub chats: Vec<ChatOnMachine>,
    /// Missing at the end.
    pub next: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatOnMachine {
    /// The harness's own name for it.
    pub session: String,
    pub folder: String,
    pub title: Option<String>,
    pub changed_at_ms: Option<i64>,
    /// The folder is still there.
    pub has_folder: bool,
    /// Missing if the folder is gone or belongs to none.
    pub repository: Option<ChatRepository>,
}

/// The repository of the folder that a chat was in, as it is now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct ChatRepository {
    /// Its own folder, also if the chat was in a worktree or further inside.
    pub folder: String,
    /// Without a password.
    pub url: Option<String>,
    /// Such as the branch that is checked out where the chat was.
    pub line: Option<String>,
    /// That is the one where new work starts anyway.
    pub is_main_line: bool,
    /// The chat was at the top of the repository or of a worktree, and not further inside.
    pub is_top: bool,
}

/// Content of `read_chat`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReadChat {
    pub harness: String,
    #[serde(default)]
    pub account: Account,
    pub session: String,
    pub folder: String,
    /// How many parts are known already.
    pub after: usize,
}

/// A chat can be too long for one answer.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChatPart {
    pub said: Vec<ChatEntry>,
    pub has_folder: bool,
    pub repository: Option<ChatRepository>,
    /// Ask again for the rest.
    pub more: bool,
}

/// What was said in a chat, oldest first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "by", rename_all = "snake_case")]
pub enum ChatEntry {
    User {
        text: String,
    },
    /// Like an entry of a turn.
    Agent {
        kind: String,
        content: Value,
    },
}
