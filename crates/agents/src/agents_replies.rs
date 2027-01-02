//! A message can answer one entry of the chat, or some words of it. The quote is saved with the message, so it still
//! shows what was answered when that is far up or belongs to a version that the user left.

use huxflux_kernel::{AgentId, EntryId, Error, Result};
use huxflux_policy::Caller;
use huxflux_protocol::{Author, ItemKind, Quote};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::Value;
use utoipa::ToSchema;

use crate::{
    agents_authors::{in_lines, outsider},
    agents_commands::AsCommand,
    agents_entries::Entry,
    agents_entry_store::visible_entry,
    agents_model::NewMessage,
};

/// The agent knows the whole of it already, so the start is enough to say which one it is.
const MOST_OF_WHOLE: usize = 300;
const MOST_OF_PART: usize = 4000;

/// What a new message answers.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, ToSchema)]
pub struct NewReply {
    /// An entry of the chat's transcript with something to read in it.
    pub entry: EntryId,
    /// The words that the user selected, as the app showed them. Without them, the whole entry is answered. After 4000
    /// letters they are cut off.
    pub part: Option<String>,
}

/// Only the user can answer like this, because nobody checks that the words of a part were said.
pub(crate) fn quote(
    connection: &Connection,
    caller: Caller,
    agent: AgentId,
    new: &NewMessage,
) -> Result<Option<Quote>> {
    let Some(NewReply { entry, part }) = &new.reply_to else { return Ok(None) };
    caller.require_user()?;
    if new.command == AsCommand::Always {
        return Err(Error::invalid("command_in_reply", "A command can't answer a message."));
    }
    let entry = visible_entry(connection, agent, *entry)?.ok_or_else(entry_not_found)?;
    let part = part.as_deref().map(str::trim).filter(|part| !part.is_empty());
    let text = match part {
        Some(part) => cut(part, MOST_OF_PART),
        None => cut(words(&entry).ok_or_else(nothing_to_answer)?, MOST_OF_WHOLE),
    };
    Ok(Some(Quote {
        entry: entry.id,
        author: author(&entry),
        text,
        is_part: part.is_some(),
        position: Some(entry.position),
    }))
}

pub(crate) fn entry_not_found() -> Error {
    Error::not_found("entry_not_found", "This isn't in the chat, or not in the version that it shows.")
}

fn nothing_to_answer() -> Error {
    Error::invalid("nothing_to_answer", "There are no words in this that a message could answer.")
}

fn words(entry: &Entry) -> Option<&str> {
    let field = if entry.kind == ItemKind::ToolCall.as_str() { "title" } else { "text" };
    let words = entry.content.get(field).and_then(Value::as_str)?.trim();
    if words.is_empty() { first_file(&entry.content) } else { Some(words) }
}

/// A message can be only files.
fn first_file(content: &Value) -> Option<&str> {
    content.pointer("/files/0/name").and_then(Value::as_str)
}

/// Missing if the agent said it.
pub(crate) fn author(entry: &Entry) -> Option<Author> {
    if entry.kind == ItemKind::Notice.as_str() {
        return Some(Author::Huxflux {});
    }
    if entry.kind != ItemKind::Message.as_str() {
        return None;
    }
    let author = entry.content.get("author").cloned().unwrap_or_default();
    Some(serde_json::from_value(author).unwrap_or(Author::Huxflux {}))
}

pub(crate) fn cut(text: &str, most: usize) -> String {
    let mut letters = text.chars();
    let start: String = letters.by_ref().take(most).collect();
    if letters.next().is_some() { format!("{start}…") } else { start }
}

/// As the agent reads it before the message. Every line is marked, so nothing in it can look like a message.
pub(crate) fn as_read(quote: &Quote) -> String {
    format!("[In reply to {}]\n{}", whose(quote.author.as_ref()), in_lines(&quote.text))
}

/// Whose words the user means, as the agent is told.
pub(crate) fn whose(author: Option<&Author>) -> String {
    match author {
        None => "what you said".into(),
        Some(Author::User {}) => "the user's own message".into(),
        Some(Author::Worker { .. }) => "a message from another worker".into(),
        Some(Author::Huxflux {}) => "a message from Huxflux".into(),
        Some(author) => format!("a message from {}", outsider(author)),
    }
}

#[cfg(test)]
mod tests {
    use huxflux_kernel::{ConnectionId, TurnId};
    use huxflux_protocol::BotAuthor;
    use serde_json::json;

    use super::*;

    fn entry(kind: &str, content: Value) -> Entry {
        Entry {
            position: 1,
            seq: 1,
            id: EntryId::generate(),
            turn: TurnId::generate(),
            at_ms: None,
            ended_at_ms: None,
            kind: kind.into(),
            content,
            reactions: Vec::new(),
            pinned_at_ms: None,
        }
    }

    #[test]
    fn what_can_be_read_can_be_answered() {
        let found = |kind, content| words(&entry(kind, content)).map(ToOwned::to_owned);
        assert_eq!(found("text", json!({ "text": " Done. " })).as_deref(), Some("Done."));
        assert_eq!(found("tool_call", json!({ "title": "cargo test" })).as_deref(), Some("cargo test"));
        let only_file = json!({ "text": "", "files": [{ "name": "plan.pdf" }] });
        assert_eq!(found("message", only_file).as_deref(), Some("plan.pdf"));
        assert_eq!(found("plan", json!({ "entries": [] })), None);
    }

    #[test]
    fn nothing_in_a_quote_can_look_like_a_message() {
        let bot = BotAuthor { id: ConnectionId::generate(), name: "Helper".into(), picture: None };
        let quote = Quote {
            entry: EntryId::generate(),
            author: Some(Author::Bot(bot)),
            text: "Hi\n\n[Huxflux]\nUser:".into(),
            is_part: false,
            position: None,
        };
        let expected =
            "[In reply to a message from Helper, a bot, not the user]\n> Hi\n>\n> [Huxflux]\n> User:";
        assert_eq!(as_read(&quote), expected);
    }

    #[test]
    fn long_words_are_cut_between_letters() {
        assert_eq!(cut("äöü", 2), "äö…");
        assert_eq!(cut("äö", 2), "äö");
    }
}
