//! Turns what an agent reports into items for the transcript.

use std::collections::HashMap;

use huxflux_kernel::{CommandId, EntryId, Error, RequestId};
use huxflux_protocol::{ItemKind, LimitPool, TokenUse};
use serde_json::{Map, Value, json};

use crate::{
    harness_compaction::Compactions,
    harness_exit::exit_code,
    harness_usage::{Context, TOKEN_USAGE, context, tokens},
};

#[derive(Debug)]
pub enum Output {
    /// An item for the transcript. An item with a known ID replaces that one.
    Entry { id: EntryId, kind: ItemKind, content: Value },
    /// More text at the end of a `text` or `thinking` item.
    Text { id: EntryId, text: String },
    /// A `permission` to give or a `form` to fill in. The agent waits for `Session::answer`.
    Asked { question: RequestId, content: Value },
    /// The message is part of the turn. What the agent says from here on comes after it.
    Added { command: CommandId },
    /// The agent no longer needs the answer.
    Withdrawn { question: RequestId },
    /// How full the agent's memory is, and what the conversation has cost so far.
    Context(Context),
    /// Tokens of one more call to a model, also of agents that this agent started itself.
    Tokens(TokenUse),
    /// The usage limits of the account that the harness is signed in to, all of them.
    Limits(Vec<LimitPool>),
    /// The settings that can be changed, such as the model, with their current values.
    Settings(Value),
    /// The commands changed. `Session::commands` has them.
    Commands,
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

#[derive(Debug, Default)]
pub(crate) struct Transcript {
    text: Option<OpenText>,
    tool_calls: HashMap<String, (EntryId, Map<String, Value>)>,
    plan: Option<EntryId>,
    has_spoken: bool,
    cursor: Option<String>,
    compactions: Compactions,
    /// Whether this turn is the user's command for it, if that is known.
    pub(crate) is_compacting: Option<bool>,
    /// Follows from the last update too.
    also: Option<Output>,
}

#[derive(Debug)]
struct OpenText {
    id: EntryId,
    kind: ItemKind,
    /// Two messages in a row can only be told apart by this.
    message: Option<String>,
}

impl Transcript {
    pub(crate) fn read(&mut self, mut update: Value) -> Option<Output> {
        let kind = update.get("sessionUpdate")?.as_str()?.to_owned();
        let meta = update.as_object_mut().and_then(|fields| {
            fields.remove("sessionUpdate");
            fields.remove("_meta")
        });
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
            self.spoke();
            self.compactions.went_on();
        }
        match kind.as_str() {
            "agent_message_chunk" => self.chunk(ItemKind::Text, &mut update),
            "agent_thought_chunk" => self.chunk(ItemKind::Thinking, &mut update),
            "tool_call" | "tool_call_update" => self.tool_call(update, meta.as_ref()),
            "plan" => {
                let id = *self.plan.get_or_insert_with(EntryId::generate);
                Some(Output::Entry { id, kind: ItemKind::Plan, content: update })
            }
            "notice" => {
                self.text = None;
                Some(Output::Entry { id: EntryId::generate(), kind: ItemKind::Notice, content: update })
            }
            "compaction_update" => {
                self.spoke();
                self.text = None;
                self.compactions.read(&update, self.is_compacting)
            }
            "usage_update" => {
                let now = context(&update)?;
                self.also = self.compactions.now_has(now.tokens);
                Some(Output::Context(now))
            }
            TOKEN_USAGE => tokens(update.get("usage")?).map(Output::Tokens),
            // Without a title, it is about something else.
            "session_info_update" => Some(Output::Title(update.get("title")?.as_str()?.to_owned())),
            "config_option_update" => Some(Output::Settings(update.get_mut("configOptions")?.take())),
            // Newer versions of ACP add kinds. Those we don't know are not shown.
            _ => None,
        }
    }

    fn spoke(&mut self) {
        self.has_spoken = true;
        self.cursor = None;
    }

    pub(crate) fn also(&mut self) -> Option<Output> {
        self.also.take()
    }

    fn chunk(&mut self, kind: ItemKind, update: &mut Value) -> Option<Output> {
        let message = update.get("messageId").and_then(Value::as_str).map(ToOwned::to_owned);
        let content = update.get_mut("content")?.take();
        let Some(text) = content.get("text").and_then(Value::as_str) else {
            self.text = None;
            return Some(Output::Entry { id: EntryId::generate(), kind: ItemKind::Content, content });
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
    fn tool_call(&mut self, update: Value, meta: Option<&Value>) -> Option<Output> {
        let call = update.get("toolCallId")?.as_str()?.to_owned();
        let Value::Object(update) = update else { return None };
        let (id, known) = self.tool_calls.entry(call).or_insert_with(|| {
            self.text = None;
            (EntryId::generate(), Map::new())
        });
        known.extend(update.into_iter().filter(|(_, value)| !value.is_null()));
        if let Some(code) = exit_code(known, meta) {
            known.insert("exitCode".into(), code.into());
        }
        Some(Output::Entry { id: *id, kind: ItemKind::ToolCall, content: Value::Object(known.clone()) })
    }

    pub(crate) fn message_added(&mut self) {
        self.text = None;
    }

    /// What comes next belongs to another message.
    pub(crate) fn user_spoke(&mut self) {
        self.text = None;
        self.plan = None;
    }

    /// Returns the name of this moment in the conversation, if the agent can go on from it later.
    pub(crate) fn turn_ended(&mut self) -> Option<String> {
        let next = Self { compactions: self.compactions.turn_ended(), ..Self::default() };
        std::mem::replace(self, next).cursor
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(updates: impl IntoIterator<Item = Value>) -> Vec<(EntryId, ItemKind, Value)> {
        let mut transcript = Transcript::default();
        let mut entries: Vec<(EntryId, ItemKind, Value)> = Vec::new();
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
            (ItemKind::Thinking, Some("Hmm.")),
            (ItemKind::Text, Some("I will look.")),
            (ItemKind::ToolCall, None),
            (ItemKind::Text, Some("Done.")),
            (ItemKind::Text, Some("Bye.")),
        ];
        assert_eq!(shown, expected);
    }

    #[test]
    fn a_tool_call_keeps_what_an_update_leaves_out() {
        let entries = play([
            json!({ "sessionUpdate": "tool_call", "toolCallId": "1", "title": "Read", "status": "pending" }),
            json!({ "sessionUpdate": "tool_call", "toolCallId": "2", "title": "Write", "status": "pending" }),
            json!({ "sessionUpdate": "tool_call_update", "toolCallId": "1", "status": "completed", "title": null }),
            json!({ "sessionUpdate": "tool_call_update", "toolCallId": "3", "status": "completed",
                "_meta": { "terminal_exit": { "exit_code": 0 } } }),
            json!({ "sessionUpdate": "tool_call_update", "toolCallId": "3", "title": "Run" }),
        ]);
        let shown: Vec<_> = entries.into_iter().map(|(_, _, content)| content).collect();
        let expected = [
            json!({ "toolCallId": "1", "title": "Read", "status": "completed" }),
            json!({ "toolCallId": "2", "title": "Write", "status": "pending" }),
            json!({ "toolCallId": "3", "status": "completed", "title": "Run", "exitCode": 0 }),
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
    fn images_are_items_of_their_own() {
        let image =
            json!({ "sessionUpdate": "agent_message_chunk", "content": { "type": "image", "data": "x" } });
        let entries =
            play([chunk("agent_message_chunk", None, "a"), image, chunk("agent_message_chunk", None, "b")]);
        assert_eq!(
            entries.iter().map(|entry| entry.1).collect::<Vec<_>>(),
            [ItemKind::Text, ItemKind::Content, ItemKind::Text]
        );
    }
}
