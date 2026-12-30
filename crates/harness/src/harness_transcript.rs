//! Turns what an agent reports into items for the transcript.

use std::collections::HashMap;

use huxflux_kernel::{CommandId, EntryId, Error, RequestId};
use serde_json::{Map, Value, json};

#[derive(Debug)]
pub enum Output {
    /// An item for the transcript. An item with a known ID replaces that one.
    ///
    /// The kinds are `text`, `thinking`, `tool_call`, `plan`, `notice` and `content`, such as an image.
    Entry { id: EntryId, kind: &'static str, content: Value },
    /// More text at the end of a `text` or `thinking` item.
    Text { id: EntryId, text: String },
    /// A `permission` to give or a `form` to fill in. The agent waits for `Session::answer`.
    Asked { question: RequestId, content: Value },
    /// The message is part of the turn. What the agent says from here on comes after it.
    Added { command: CommandId },
    /// The agent no longer needs the answer.
    Withdrawn { question: RequestId },
    /// How full the agent's memory is, and what it cost so far.
    Usage(Value),
    /// Tokens of one more call to a model, also of agents that this agent started itself.
    Tokens {
        /// Without those read from the prompt cache, which cost little.
        new: u64,
        cached: u64,
    },
    /// The settings that can be changed, such as the model, with their current values.
    Settings(Value),
    /// What the harness calls this conversation.
    Title(String),
    /// The turn is over. Everything that belongs to it came before this.
    Ended(Ended),
}

#[derive(Debug)]
pub enum Ended {
    Finished,
    Stopped,
    Failed(Error),
    /// The user's plan is used up. The time is missing if the harness didn't say when it resets.
    UsageLimit {
        error: Error,
        resets_at_ms: Option<i64>,
    },
}

/// Not in ACP's stable part yet. Harnesses send it because we say that we read it.
const TOKEN_USAGE: &str = "token_usage";

/// Reads what an agent that this agent started itself used. The rest of what it does isn't shown.
pub(crate) fn tokens_of_another(update: &Value) -> Option<Output> {
    if update.get("sessionUpdate")? == TOKEN_USAGE { tokens(update) } else { None }
}

fn tokens(update: &Value) -> Option<Output> {
    let count = |field: &str| update.get("usage")?.get(field)?.as_u64();
    let (total, cached) = (count("totalTokens")?, count("cachedReadTokens").unwrap_or(0));
    Some(Output::Tokens { new: total.saturating_sub(cached), cached })
}

#[derive(Debug, Default)]
pub(crate) struct Transcript {
    text: Option<OpenText>,
    tool_calls: HashMap<String, (EntryId, Map<String, Value>)>,
    plan: Option<EntryId>,
    has_spoken: bool,
    cursor: Option<String>,
}

#[derive(Debug)]
struct OpenText {
    id: EntryId,
    kind: &'static str,
    /// Two messages in a row can only be told apart by this.
    message: Option<String>,
}

impl Transcript {
    pub(crate) fn read(&mut self, mut update: Value) -> Option<Output> {
        let kind = update.get("sessionUpdate")?.as_str()?.to_owned();
        if let Some(fields) = update.as_object_mut() {
            fields.remove("sessionUpdate");
            fields.remove("_meta");
        }
        if kind == "cursor_update" {
            // One from before the first words is about what came before this turn.
            let can_fork =
                self.has_spoken && update.pointer("/capabilities/fork").is_some_and(Value::is_object);
            self.cursor = update.get("cursorId")?.as_str().filter(|_| can_fork).map(ToOwned::to_owned);
            return None;
        }
        if matches!(
            kind.as_str(),
            "agent_message_chunk" | "agent_thought_chunk" | "tool_call" | "tool_call_update"
        ) {
            self.has_spoken = true;
            self.cursor = None;
        }
        match kind.as_str() {
            "agent_message_chunk" => self.chunk("text", &mut update),
            "agent_thought_chunk" => self.chunk("thinking", &mut update),
            "tool_call" | "tool_call_update" => self.tool_call(update),
            "plan" => {
                let id = *self.plan.get_or_insert_with(EntryId::generate);
                Some(Output::Entry { id, kind: "plan", content: update })
            }
            "notice" => {
                self.text = None;
                Some(Output::Entry { id: EntryId::generate(), kind: "notice", content: update })
            }
            "usage_update" => Some(Output::Usage(update)),
            TOKEN_USAGE => tokens(&update),
            // Without a title, it is about something else.
            "session_info_update" => Some(Output::Title(update.get("title")?.as_str()?.to_owned())),
            "config_option_update" => Some(Output::Settings(update.get_mut("configOptions")?.take())),
            // Newer versions of ACP add kinds. Those we don't know are not shown.
            _ => None,
        }
    }

    fn chunk(&mut self, kind: &'static str, update: &mut Value) -> Option<Output> {
        let message = update.get("messageId").and_then(Value::as_str).map(ToOwned::to_owned);
        let content = update.get_mut("content")?.take();
        let Some(text) = content.get("text").and_then(Value::as_str) else {
            self.text = None;
            return Some(Output::Entry { id: EntryId::generate(), kind: "content", content });
        };
        if let Some(open) = &self.text
            && open.kind == kind
            && open.message == message
        {
            return Some(Output::Text { id: open.id, text: text.to_owned() });
        }
        let id = EntryId::generate();
        self.text = Some(OpenText { id, kind, message });
        Some(Output::Entry { id, kind, content: json!({ "text": text }) })
    }

    /// Updates contain only what changed, but each item we pass on is complete.
    fn tool_call(&mut self, update: Value) -> Option<Output> {
        let call = update.get("toolCallId")?.as_str()?.to_owned();
        let Value::Object(update) = update else { return None };
        let (id, known) = self.tool_calls.entry(call).or_insert_with(|| {
            self.text = None;
            (EntryId::generate(), Map::new())
        });
        known.extend(update.into_iter().filter(|(_, value)| !value.is_null()));
        Some(Output::Entry { id: *id, kind: "tool_call", content: Value::Object(known.clone()) })
    }

    pub(crate) fn message_added(&mut self) {
        self.text = None;
    }

    /// Returns the name of this moment in the conversation, if the agent can go on from it later.
    pub(crate) fn turn_ended(&mut self) -> Option<String> {
        std::mem::take(self).cursor
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(updates: impl IntoIterator<Item = Value>) -> Vec<(EntryId, &'static str, Value)> {
        let mut transcript = Transcript::default();
        let mut entries: Vec<(EntryId, &'static str, Value)> = Vec::new();
        for output in updates.into_iter().filter_map(|update| transcript.read(update)) {
            match output {
                Output::Entry { id, kind, content } => match entries.iter_mut().find(|known| known.0 == id) {
                    Some(known) => known.2 = content,
                    None => entries.push((id, kind, content)),
                },
                Output::Text { id, text } => {
                    let known = entries.iter_mut().find(|known| known.0 == id).unwrap();
                    let all = format!("{}{text}", known.2["text"].as_str().unwrap());
                    known.2 = json!({ "text": all });
                }
                other => panic!("{other:?}"),
            }
        }
        entries
    }

    fn chunk(kind: &str, message: Option<&str>, text: &str) -> Value {
        json!({ "sessionUpdate": kind, "messageId": message, "content": { "type": "text", "text": text } })
    }

    #[test]
    fn text_is_joined_until_something_else_comes() {
        let tool = json!({ "sessionUpdate": "tool_call", "toolCallId": "1", "title": "Read" });
        let entries = play([
            chunk("agent_thought_chunk", None, "Hm"),
            chunk("agent_thought_chunk", None, "m."),
            chunk("agent_message_chunk", None, "I will "),
            chunk("agent_message_chunk", None, "look."),
            tool,
            chunk("agent_message_chunk", Some("a"), "Done."),
            chunk("agent_message_chunk", Some("b"), "Bye."),
        ]);
        let shown: Vec<_> =
            entries.iter().map(|(_, kind, content)| (*kind, content["text"].as_str())).collect();
        let expected = [
            ("thinking", Some("Hmm.")),
            ("text", Some("I will look.")),
            ("tool_call", None),
            ("text", Some("Done.")),
            ("text", Some("Bye.")),
        ];
        assert_eq!(shown, expected);
    }

    #[test]
    fn a_tool_call_keeps_what_an_update_leaves_out() {
        let entries = play([
            json!({ "sessionUpdate": "tool_call", "toolCallId": "1", "title": "Read", "status": "pending" }),
            json!({ "sessionUpdate": "tool_call", "toolCallId": "2", "title": "Write", "status": "pending" }),
            json!({ "sessionUpdate": "tool_call_update", "toolCallId": "1", "status": "completed", "title": null }),
            json!({ "sessionUpdate": "tool_call_update", "toolCallId": "3", "status": "completed" }),
        ]);
        let shown: Vec<_> = entries.into_iter().map(|(_, _, content)| content).collect();
        let expected = [
            json!({ "toolCallId": "1", "title": "Read", "status": "completed" }),
            json!({ "toolCallId": "2", "title": "Write", "status": "pending" }),
            json!({ "toolCallId": "3", "status": "completed" }),
        ];
        assert_eq!(shown, expected);
    }

    #[test]
    fn a_plan_is_one_item_and_unknown_things_are_skipped() {
        let plan = |entries: Value| json!({ "sessionUpdate": "plan", "entries": entries });
        let entries = play([
            plan(json!([1])),
            json!({ "sessionUpdate": "from_the_future" }),
            json!({ "sessionUpdate": "agent_message_chunk" }),
            json!({ "sessionUpdate": 5 }),
            json!("nonsense"),
            plan(json!([1, 2])),
        ]);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].2, json!({ "entries": [1, 2] }));
    }

    #[test]
    fn only_a_cursor_after_the_last_words_is_the_end_of_the_turn() {
        let cursor = |id: &str| json!({ "sessionUpdate": "cursor_update", "cursorId": id, "capabilities": { "fork": {} } });
        let end = |updates: Vec<Value>| {
            let mut transcript = Transcript::default();
            for update in updates {
                drop(transcript.read(update));
            }
            transcript.turn_ended()
        };
        let words = || chunk("agent_message_chunk", None, "Hi.");
        assert_eq!(end(vec![cursor("before"), words(), cursor("after")]), Some("after".into()));
        assert_eq!(end(vec![cursor("before"), words()]), None);
        assert_eq!(end(vec![words(), cursor("middle"), words()]), None);
        assert_eq!(end(vec![cursor("before")]), None);
        let fixed = json!({ "sessionUpdate": "cursor_update", "cursorId": "x", "capabilities": {} });
        assert_eq!(end(vec![words(), cursor("after"), fixed]), None, "the end is where it can't fork");
    }

    #[test]
    fn tokens_from_the_cache_are_counted_apart() {
        let read = |usage: Value| {
            let update = json!({ "sessionUpdate": "token_usage", "usage": usage });
            let same = |output| match output {
                Some(Output::Tokens { new, cached }) => Some((new, cached)),
                _ => None,
            };
            assert_eq!(same(tokens_of_another(&update)), same(Transcript::default().read(update.clone())));
            same(tokens_of_another(&update))
        };
        assert_eq!(read(json!({ "totalTokens": 900, "cachedReadTokens": 700 })), Some((200, 700)));
        assert_eq!(read(json!({ "totalTokens": 900, "cachedReadTokens": null })), Some((900, 0)));
        assert_eq!(read(json!({ "totalTokens": 1, "cachedReadTokens": 2 })), Some((0, 2)));
        assert_eq!(read(json!({ "inputTokens": 5 })), None);
        assert!(tokens_of_another(&json!({ "sessionUpdate": "plan", "entries": [] })).is_none());
    }

    #[test]
    fn images_are_items_of_their_own() {
        let image =
            json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "image", "data": "x" } });
        let entries =
            play([chunk("agent_message_chunk", None, "a"), image, chunk("agent_message_chunk", None, "b")]);
        assert_eq!(entries.iter().map(|entry| entry.1).collect::<Vec<_>>(), ["text", "content", "text"]);
    }
}
