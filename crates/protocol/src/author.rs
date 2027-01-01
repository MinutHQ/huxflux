//! Who wrote a message. Apps show exactly this, so nobody can pose as someone else with a name or with text.

use huxflux_kernel::{AgentId, ConnectionId, FileHash};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Only `user` has the user's own words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Author {
    User {},
    /// Another worker, such as the leader of its project.
    Worker {
        agent: AgentId,
    },
    /// Huxflux itself, to pass on news or an answer.
    Huxflux {},
    /// An agent of another system. Always show that it is a bot, and its `system`.
    Bot(BotAuthor),
    /// A person without an account here, who writes through a bot. Show this as "Kim, through Helper".
    Guest {
        /// Their ID in the system of the bot, because names can be the same.
        id: String,
        name: String,
        through: BotAuthor,
    },
}

/// As it was when it wrote.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct BotAuthor {
    /// Names can be the same, and this can't.
    pub id: ConnectionId,
    pub name: String,
    /// Where it lives. Missing if the user only gave it a key.
    pub system: Option<String>,
    /// Load it from `/v1/files/{hash}`.
    pub picture: Option<FileHash>,
}

/// Who a message is for. Saved as IDs, so a new name changes nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Tag {
    /// The worker in this chat.
    Worker {},
    Bot {
        bot: ConnectionId,
    },
    /// The user, who finds it in "Needs you" and gets a notification.
    User {},
}

impl Author {
    pub const fn worker(&self) -> Option<AgentId> {
        match self {
            Self::Worker { agent } => Some(*agent),
            _ => None,
        }
    }

    /// The bot that it came from, also if a guest wrote it.
    pub const fn bot(&self) -> Option<&BotAuthor> {
        match self {
            Self::Bot(bot) | Self::Guest { through: bot, .. } => Some(bot),
            _ => None,
        }
    }

    pub const fn is_user(&self) -> bool {
        matches!(self, Self::User {})
    }
}
