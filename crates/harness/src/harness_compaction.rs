//! When a harness makes the conversation shorter, so that its model has room again.

use huxflux_kernel::EntryId;
use huxflux_protocol::ItemKind;
use serde_json::{Map, Value};

use crate::harness_transcript::Output;

/// Harnesses report no numbers with it, so they come from what else they say about the memory of the agent.
#[derive(Debug, Default)]
pub(crate) struct Compactions {
    /// How full the memory is.
    tokens: Option<u64>,
    last: Option<Compaction>,
}

#[derive(Debug)]
struct Compaction {
    id: EntryId,
    name: String,
    content: Map<String, Value>,
    /// Since it began. The last number before it is done is usually the new one.
    tokens: Option<u64>,
    /// It is done, and nothing was said since.
    waits_for_tokens: bool,
}

impl Compactions {
    pub(crate) fn read(&mut self, update: &Value, by_user: Option<bool>) -> Option<Output> {
        let name = update.get("compactionId")?.as_str()?;
        if self.last.as_ref().is_none_or(|last| last.name != name) {
            let mut content = Map::new();
            content.extend(
                by_user.map(|user| ("started_by".into(), if user { "user" } else { "harness" }.into())),
            );
            content.extend(self.tokens.map(|tokens| ("tokens_before".into(), tokens.into())));
            self.last = Some(Compaction {
                id: EntryId::generate(),
                name: name.into(),
                content,
                tokens: None,
                waits_for_tokens: false,
            });
        }
        let last = self.last.as_mut()?;
        for field in ["status", "error"] {
            if let Some(text) = update.get(field).filter(|text| text.is_string()) {
                last.content.insert(field.into(), text.clone());
            }
        }
        if update.get("status").is_some_and(|status| status == "completed")
            && !last.content.contains_key("tokens_after")
        {
            last.waits_for_tokens = !last.has_now(last.tokens);
        }
        Some(last.entry())
    }

    /// Returns the entry of a compaction if this completes it.
    pub(crate) fn now_has(&mut self, tokens: u64) -> Option<Output> {
        self.tokens = Some(tokens).filter(|tokens| *tokens > 0);
        let last = self.last.as_mut()?;
        last.tokens = self.tokens;
        (std::mem::take(&mut last.waits_for_tokens) && last.has_now(self.tokens)).then(|| last.entry())
    }

    /// From here on, the memory also has something new.
    pub(crate) fn went_on(&mut self) {
        if let Some(last) = &mut self.last {
            last.waits_for_tokens = false;
        }
    }

    /// What the next turn needs to know.
    pub(crate) fn turn_ended(&mut self) -> Self {
        Self { tokens: self.tokens, last: None }
    }
}

impl Compaction {
    /// False for a number that can't be right, because the conversation got shorter.
    fn has_now(&mut self, tokens: Option<u64>) -> bool {
        let before = self.content.get("tokens_before").and_then(Value::as_u64);
        let Some(after) = tokens.filter(|after| before.is_none_or(|before| *after < before)) else {
            return false;
        };
        self.content.insert("tokens_after".into(), after.into());
        true
    }

    fn entry(&self) -> Output {
        Output::Entry {
            id: self.id,
            kind: ItemKind::Compaction,
            content: Value::Object(self.content.clone()),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn update(name: &str, status: &str) -> Value {
        json!({ "compactionId": name, "status": status })
    }

    fn content(output: Option<Output>) -> (EntryId, Value) {
        let Some(Output::Entry { id, kind: ItemKind::Compaction, content }) = output else {
            panic!("{output:?}")
        };
        (id, content)
    }

    #[test]
    fn it_is_one_entry_with_the_tokens_reported_around_it() {
        let mut all = Compactions::default();
        assert!(all.now_has(900).is_none());
        let (first, started) = content(all.read(&update("a", "in_progress"), Some(false)));
        let expected = json!({ "started_by": "harness", "status": "in_progress", "tokens_before": 900 });
        assert_eq!(started, expected);
        content(all.read(&update("a", "completed"), Some(false)));
        let (last, done) = content(all.now_has(100));
        assert_eq!((last, &done["tokens_after"], &done["status"]), (first, &json!(100), &json!("completed")));
        assert!(all.now_has(150).is_none(), "that is the next message");

        let (second, started) = content(all.read(&update("b", "in_progress"), Some(true)));
        assert_ne!(second, first);
        assert_eq!((&started["started_by"], &started["tokens_before"]), (&json!("user"), &json!(150)));
        assert!(
            all.now_has(140).is_none() && all.now_has(50).is_none(),
            "the model that shortens it counts too"
        );
        assert_eq!(content(all.read(&update("b", "completed"), Some(true))).1["tokens_after"], 50);
        let (_, again) = content(all.read(&update("b", "completed"), Some(true)));
        assert_eq!(again["tokens_after"], 50);
    }

    #[test]
    fn numbers_that_nobody_reported_are_missing() {
        let mut all = Compactions::default();
        let (_, done) = content(all.read(&update("a", "completed"), None));
        assert_eq!(done, json!({ "status": "completed" }));
        assert!(all.now_has(0).is_none(), "unknown");
        content(all.read(&update("b", "completed"), Some(false)));
        all.went_on();
        assert!(all.now_has(70).is_none(), "the answer is in it already");
        content(all.read(&update("c", "completed"), Some(false)));
        assert!(all.now_has(80).is_none(), "more than before");
    }

    #[test]
    fn a_failure_says_why_and_the_next_turn_knows_the_tokens() {
        let mut all = Compactions::default();
        all.now_has(900);
        all.read(&update("a", "in_progress"), Some(true));
        let failed = json!({ "compactionId": "a", "status": "failed", "error": "No model" });
        let (_, failed) = content(all.read(&failed, Some(true)));
        assert_eq!((&failed["status"], &failed["error"]), (&json!("failed"), &json!("No model")));
        let mut next = all.turn_ended();
        assert_eq!(content(next.read(&update("b", "in_progress"), Some(false))).1["tokens_before"], 900);
    }
}
