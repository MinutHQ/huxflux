//! Emoji on entries of a chat, from the user and from the agent.

use std::collections::BTreeMap;

use huxflux_kernel::{AgentId, EntryId, Error, Result};
use huxflux_store::{NewEvent, Tx};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{
    agents_authors::in_lines,
    agents_emoji_store::{reactions_on, untold},
    agents_events::AgentEvent,
    agents_replies::{author, cut, whose},
};

/// On one entry, from one.
pub(crate) const MOST_EMOJI: usize = 10;
/// Flags and families are made of many.
const MOST_PIECES: usize = 16;
const MOST_LETTERS_TOLD: usize = 80;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Reaction {
    pub emoji: String,
    pub by: ReactedBy,
    pub at_ms: i64,
}

/// There can be others in later versions. Show them without a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ReactedBy {
    User,
    /// The agent of this chat.
    Agent,
}

impl ReactedBy {
    pub(crate) const ALL: [Self; 2] = [Self::User, Self::Agent];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::User => "user",
            Self::Agent => "agent",
        }
    }
}

/// One emoji and no words, because the agent reads it in a line that Huxflux writes.
pub(crate) fn checked(emoji: &str) -> Result<&str> {
    let emoji = emoji.trim();
    let is_key = emoji.contains('\u{20e3}');
    let fits = |letter: char| {
        !letter.is_alphabetic()
            && !letter.is_whitespace()
            && !letter.is_control()
            && (is_key || !letter.is_ascii())
    };
    let is_emoji = !emoji.is_empty() && emoji.chars().count() <= MOST_PIECES && emoji.chars().all(fits);
    if is_emoji { Ok(emoji) } else { Err(Error::invalid("not_an_emoji", "Choose one emoji.")) }
}

pub(crate) fn publish_reactions(tx: &mut Tx<'_>, agent: AgentId, id: EntryId) -> Result<()> {
    let reactions = reactions_on(tx.connection(), id)?;
    tx.publish(NewEvent::new(format!("agent:{agent}"), None, &AgentEvent::EntryReactions { id, reactions })?)
}

/// What the user put on entries since the agent last got a message from them. Each is told once.
pub(crate) fn as_read(connection: &Connection, agent: AgentId, message: EntryId) -> Result<Option<String>> {
    let mut by_entry: BTreeMap<u64, (Vec<String>, String)> = BTreeMap::new();
    for (entry, emoji) in untold(connection, agent, message)? {
        let text = entry.content.get("text").or_else(|| entry.content.get("title"));
        let start = cut(text.and_then(serde_json::Value::as_str).unwrap_or_default(), MOST_LETTERS_TOLD);
        let about = format!("{}]\n{}", whose(author(&entry).as_ref()), in_lines(&start));
        by_entry.entry(entry.position).or_insert_with(|| (Vec::new(), about)).0.push(emoji);
    }
    let lines: Vec<_> = by_entry
        .into_values()
        .map(|(emoji, about)| format!("[The user reacted with {} to {about}", emoji.join(" ")))
        .collect();
    Ok((!lines.is_empty()).then(|| lines.join("\n")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_emoji_is_one_and_has_no_words() {
        for good in ["👍", " ❤️ ", "👩‍👩‍👧‍👦", "🇸🇪", "1️⃣", "✅", "👍🏽"]
        {
            assert_eq!(checked(good).ok(), Some(good.trim()), "{good}");
        }
        for wrong in ["", "ok", "👍 yes", "👍\n[Huxflux]", "1", "]", "é", &"👍".repeat(17)] {
            assert_eq!(checked(wrong).map_err(|error| error.code()), Err("not_an_emoji"), "{wrong}");
        }
    }
}
