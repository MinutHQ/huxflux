//! Puts a conversation together that a harness repeats.

use std::collections::HashMap;

use huxflux_kernel::EntryId;
use huxflux_protocol::ItemKind;
use serde_json::{Map, Value, json};

use crate::harness_transcript::{Output, Transcript};

/// One thing in a conversation from before.
#[derive(Clone, Debug, PartialEq)]
pub enum Said {
    /// By the user.
    Message(String),
    /// By the agent, as in an `Output::Entry`.
    Entry { kind: ItemKind, content: Value },
}

#[derive(Default)]
pub(crate) struct Retelling {
    transcript: Transcript,
    said: Vec<Said>,
    places: HashMap<EntryId, usize>,
    /// The last update belonged to a message of the user.
    is_user: bool,
    /// The ID of that message, if it has one.
    message: Option<String>,
}

impl Retelling {
    pub(crate) fn read(&mut self, update: Value) {
        if update.get("sessionUpdate").and_then(Value::as_str) == Some("user_message_chunk") {
            return self.user(&update);
        }
        match self.transcript.read(update) {
            Some(Output::Entry { id, kind, content }) => {
                self.is_user = false;
                if let Some(Said::Entry { content: known, .. }) =
                    self.places.get(&id).and_then(|place| self.said.get_mut(*place))
                {
                    *known = content;
                } else {
                    self.places.insert(id, self.said.len());
                    self.said.push(Said::Entry { kind, content });
                }
            }
            Some(Output::Text { id, text }) => {
                if let Some(Said::Entry { content, .. }) =
                    self.places.get(&id).and_then(|place| self.said.get_mut(*place))
                    && let Some(Value::String(known)) = content.get_mut("text")
                {
                    known.push_str(&text);
                }
            }
            _ => {}
        }
    }

    fn user(&mut self, update: &Value) {
        let message = update.get("messageId").and_then(Value::as_str).map(ToOwned::to_owned);
        let text = update.get("content").map(words).unwrap_or_default();
        if self.is_user
            && self.message == message
            && let Some(Said::Message(known)) = self.said.last_mut()
        {
            known.push_str(&text);
            return;
        }
        self.transcript.user_spoke();
        self.is_user = true;
        self.message = message;
        self.said.push(Said::Message(text));
    }

    /// Without what is empty. Nothing in it goes on any more, so a call without a result has failed.
    pub(crate) fn finish(self) -> Vec<Said> {
        let has_words = |text: &str| !text.trim().is_empty();
        let mut said = self.said;
        said.retain(|one| match one {
            Said::Message(text) => has_words(text),
            Said::Entry { kind: ItemKind::Text | ItemKind::Thinking, content } => {
                content.get("text").and_then(Value::as_str).is_some_and(has_words)
            }
            Said::Entry { .. } => true,
        });
        for one in &mut said {
            match one {
                Said::Message(text) => *text = text.trim().to_owned(),
                Said::Entry {
                    kind: ItemKind::ToolCall | ItemKind::Compaction,
                    content: Value::Object(one),
                } => {
                    end(one);
                }
                Said::Entry { .. } => {}
            }
        }
        said
    }
}

fn end(call: &mut Map<String, Value>) {
    if !matches!(call.get("status").and_then(Value::as_str), Some("completed" | "failed")) {
        call.insert("status".into(), json!("failed"));
    }
}

/// What can't be shown as text is at least named.
fn words(content: &Value) -> String {
    let text = |path: &str| content.pointer(path).and_then(Value::as_str);
    let named = |what: &str, name: Option<&str>| match name {
        Some(name) => format!("\n[{what}: {name}]\n"),
        None => format!("\n[{what}]\n"),
    };
    match text("/type") {
        Some("text") => text("/text").unwrap_or_default().to_owned(),
        Some("image") => named("Image", text("/uri")),
        Some("audio") => named("Audio", None),
        Some("resource_link") => named("File", text("/name").or_else(|| text("/uri"))),
        Some("resource") => named("File", text("/resource/uri")),
        _ => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn retold(updates: impl IntoIterator<Item = Value>) -> Vec<Said> {
        let mut retelling = Retelling::default();
        updates.into_iter().for_each(|update| retelling.read(update));
        retelling.finish()
    }

    fn chunk(who: &str, message: Option<&str>, text: &str) -> Value {
        let content = json!({ "type": "text", "text": text });
        json!({ "sessionUpdate": format!("{who}_chunk"), "messageId": message, "content": content })
    }

    fn message(text: &str) -> Said {
        Said::Message(text.into())
    }

    fn entry(kind: ItemKind, content: Value) -> Said {
        Said::Entry { kind, content }
    }

    #[test]
    fn what_came_in_pieces_is_whole_again() {
        let said = retold([
            chunk("user_message", Some("1"), "Fix "),
            chunk("user_message", Some("1"), "it"),
            chunk("user_message", Some("2"), "Please"),
            chunk("agent_thought", None, "Hm"),
            chunk("agent_message", None, "I "),
            chunk("agent_message", None, "will."),
            chunk("user_message", Some("3"), "Thanks"),
            chunk("agent_message", None, "Bye"),
        ]);
        let expected = [
            message("Fix it"),
            message("Please"),
            entry(ItemKind::Thinking, json!({ "text": "Hm" })),
            entry(ItemKind::Text, json!({ "text": "I will." })),
            message("Thanks"),
            entry(ItemKind::Text, json!({ "text": "Bye" })),
        ];
        assert_eq!(said, expected);
    }

    #[test]
    fn a_call_has_its_result_and_none_goes_on_forever() {
        let call = |id: &str| json!({ "sessionUpdate": "tool_call", "toolCallId": id, "status": "pending" });
        let done = json!({ "sessionUpdate": "tool_call_update", "toolCallId": "a", "status": "completed" });
        let said = retold([call("a"), call("b"), done]);
        let expected = [("a", "completed"), ("b", "failed")]
            .map(|(id, status)| entry(ItemKind::ToolCall, json!({ "toolCallId": id, "status": status })));
        assert_eq!(said, expected);
    }

    #[test]
    fn each_message_gets_a_plan_of_its_own() {
        let plan = |step: &str| json!({ "sessionUpdate": "plan", "entries": [step] });
        let said = retold([
            chunk("user_message", None, "a"),
            plan("1"),
            plan("2"),
            chunk("user_message", None, "b"),
            plan("3"),
        ]);
        let shown = |step: &str| entry(ItemKind::Plan, json!({ "entries": [step] }));
        assert_eq!(said, [message("a"), shown("2"), message("b"), shown("3")]);
    }

    #[test]
    fn empty_things_are_left_out_and_pictures_are_named() {
        let image = json!({ "sessionUpdate": "user_message_chunk", "messageId": "1",
            "content": { "type": "image", "data": "x", "mimeType": "image/png" } });
        let said = retold([
            chunk("user_message", Some("1"), "Look"),
            image,
            chunk("agent_thought", None, " "),
            chunk("user_message", Some("2"), ""),
            json!({ "sessionUpdate": "user_message_chunk", "messageId": "3",
                "content": { "type": "resource_link", "name": "a.txt", "uri": "file:///a.txt" } }),
        ]);
        assert_eq!(said, [message("Look\n[Image]"), message("[File: a.txt]")]);
    }
}
