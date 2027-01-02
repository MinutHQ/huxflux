//! What an app has of one request, and what has changed in it since the app heard of it the last time.

use std::collections::{BTreeMap, HashMap, HashSet};

use serde_json::Value;

use crate::{sdk_events::Event, sdk_problem::Problem};

/// Something new about followed data. All JSON is as the API describes it, also what this SDK doesn't know.
///
/// If it isn't fresh, it can be old: it is the local copy, or nothing new arrives now. `seq` is the last event in it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Update {
    /// Everything, in place of what you have.
    Whole { json: String, is_fresh: bool, seq: u64 },
    /// Apply these three in this order. All are empty if only `is_fresh` or `seq` are new.
    Changed {
        /// The IDs of all items in their order, if an item was added, removed or moved.
        ids: Option<Vec<String>>,
        /// Whole items that are new or different.
        items: Vec<String>,
        /// To put at the end of `content.text`.
        texts: Vec<MoreText>,
        is_fresh: bool,
        seq: u64,
    },
    /// The hub refused the request, such as for something that is gone. What you have stays.
    Refused(Problem),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MoreText {
    pub id: String,
    pub text: String,
}

#[derive(Debug)]
pub(crate) enum Contents {
    /// A list whose items have an `id`.
    Items(Vec<(String, Value)>),
    Other(Value),
}

/// What the app doesn't know yet. Small, because it names items and has no copies of them.
#[derive(Debug, Default)]
pub(crate) struct Pending {
    whole: bool,
    order: bool,
    items: HashSet<String>,
    texts: BTreeMap<String, String>,
    /// How fresh it is, or up to where.
    state: bool,
    refused: Option<Problem>,
}

/// What an event means for a chat.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Meaning {
    Done,
    /// It has to be loaded again.
    Load,
}

impl Contents {
    pub(crate) fn new(data: Value) -> Self {
        let id = |one: &Value| one.get("id").and_then(Value::as_str).map(ToOwned::to_owned);
        match data {
            Value::Array(all) => {
                let ids: Option<Vec<String>> = all.iter().map(id).collect();
                let is_one_each = |ids: &Vec<String>| ids.iter().collect::<HashSet<_>>().len() == ids.len();
                match ids.filter(is_one_each) {
                    Some(ids) => Self::Items(ids.into_iter().zip(all).collect()),
                    None => Self::Other(Value::Array(all)),
                }
            }
            other => Self::Other(other),
        }
    }

    pub(crate) fn items(&self) -> &[(String, Value)] {
        match self {
            Self::Items(items) => items,
            Self::Other(_) => &[],
        }
    }

    pub(crate) fn to_json(&self) -> String {
        match self {
            Self::Other(value) => value.to_string(),
            Self::Items(items) => {
                let mut text = String::from("[");
                for (index, (_, item)) in items.iter().enumerate() {
                    if index > 0 {
                        text.push(',');
                    }
                    text.push_str(&item.to_string());
                }
                text.push(']');
                text
            }
        }
    }

    /// Takes what was loaded, and notes what is different.
    pub(crate) fn replace(&mut self, new: Value, pending: &mut Pending) {
        let new = Self::new(new);
        match (&*self, &new) {
            (Self::Items(before), Self::Items(now)) => {
                pending.order |= !before.iter().map(|(id, _)| id).eq(now.iter().map(|(id, _)| id));
                let before: HashMap<_, _> = before.iter().map(|(id, item)| (id, item)).collect();
                for (id, _) in now.iter().filter(|(id, item)| before.get(id) != Some(&item)) {
                    pending.change(id);
                }
            }
            (Self::Other(before), Self::Other(now)) => pending.whole |= before != now,
            _ => pending.whole = true,
        }
        *self = new;
    }

    /// Older items, at the end. Returns how many were new.
    pub(crate) fn add_older(&mut self, older: Value, pending: &mut Pending) -> usize {
        let (Self::Items(items), Self::Items(older)) = (self, Self::new(older)) else { return 0 };
        let known: HashSet<_> = items.iter().map(|(id, _)| id.clone()).collect();
        let before = items.len();
        for (id, item) in older.into_iter().filter(|(id, _)| !known.contains(id)) {
            pending.order = true;
            pending.change(&id);
            items.push((id, item));
        }
        items.len() - before
    }

    /// What an agent does now, in a list of agents or in the agent itself.
    pub(crate) fn hear_doing(&mut self, event: &Event, pending: &mut Pending) {
        let Some(agent) = event.topic.strip_prefix("agent:") else { return };
        let item = match self {
            Self::Items(items) => items.iter_mut().find(|(id, _)| id == agent).map(|(_, item)| item),
            Self::Other(one) => Some(one).filter(|one| one.get("id").and_then(Value::as_str) == Some(agent)),
        };
        // Other lists can have items with the ID of an agent too.
        let Some(now) = item.and_then(|item| item.get_mut("doing")) else { return };
        let new = event.data.get("doing").unwrap_or(&Value::Null);
        if now != new {
            new.clone_into(now);
            match self {
                Self::Items(_) => pending.change(agent),
                Self::Other(_) => pending.everything(),
            }
        }
    }

    /// Follows a chat, newest first, with nothing but its events.
    pub(crate) fn hear(&mut self, event: &Event, pending: &mut Pending) -> Meaning {
        let Self::Items(items) = self else { return Meaning::Load };
        let Some(id) = event.data.get("id").and_then(Value::as_str) else { return Meaning::Load };
        // The newest change most, and they are at the start.
        let known = items.iter_mut().find(|(known, _)| known == id).map(|(_, item)| item);
        match (&*event.kind, known) {
            ("entry.added", None) => {
                items.insert(0, (id.to_owned(), event.data.clone()));
                pending.order = true;
                pending.change(id);
            }
            ("entry.changed", Some(item)) => {
                let (Some(item), Some(content)) = (item.as_object_mut(), event.data.get("content")) else {
                    return Meaning::Load;
                };
                item.insert("content".into(), content.clone());
                if let Some(ended) = event.data.get("ended_at_ms") {
                    item.insert("ended_at_ms".into(), ended.clone());
                }
                pending.change(id);
            }
            ("entry.reactions" | "entry.pinned", Some(item)) => {
                let (Some(item), Some(new)) = (item.as_object_mut(), event.data.as_object()) else {
                    return Meaning::Load;
                };
                item.extend(new.clone());
                pending.change(id);
            }
            ("entry.text", Some(item)) => {
                let text = item.get_mut("content").and_then(|content| content.get_mut("text"));
                let (Some(Value::String(text)), Some(more)) =
                    (text, event.data.get("text").and_then(Value::as_str))
                else {
                    return Meaning::Load;
                };
                text.push_str(more);
                pending.add_text(id, more);
            }
            // About an older entry that wasn't loaded, or something new.
            _ => {}
        }
        Meaning::Done
    }
}

impl Pending {
    fn change(&mut self, id: &str) {
        self.texts.remove(id);
        if !self.items.contains(id) {
            self.items.insert(id.to_owned());
        }
    }

    fn add_text(&mut self, id: &str, more: &str) {
        if self.items.contains(id) {
            return;
        }
        match self.texts.get_mut(id) {
            Some(text) => text.push_str(more),
            None => drop(self.texts.insert(id.to_owned(), more.to_owned())),
        }
    }

    pub(crate) fn everything(&mut self) {
        self.whole = true;
    }

    /// Even if the contents are the same.
    pub(crate) fn state(&mut self) {
        self.state = true;
    }

    pub(crate) fn refuse(&mut self, problem: Problem) {
        self.refused = Some(problem);
    }

    pub(crate) fn is_refused(&self) -> bool {
        self.refused.is_some()
    }

    pub(crate) fn take_refused(&mut self) -> Option<Problem> {
        self.refused.take()
    }

    pub(crate) fn is_empty(&self) -> bool {
        !(self.whole || self.order || self.state || self.is_refused())
            && self.items.is_empty()
            && self.texts.is_empty()
    }

    /// What the app should hear now.
    pub(crate) fn take(&mut self, contents: &Contents, is_fresh: bool, seq: u64) -> Update {
        let Self { whole, order, items, texts, .. } = std::mem::take(self);
        let all = contents.items();
        // Then it isn't worth it to say what has changed.
        if whole || (!all.is_empty() && items.len() == all.len() && order) {
            return Update::Whole { json: contents.to_json(), is_fresh, seq };
        }
        let has = |id: &str| all.iter().any(|(known, _)| known == id);
        Update::Changed {
            ids: order.then(|| all.iter().map(|(id, _)| id.clone()).collect()),
            items: all
                .iter()
                .filter(|(id, _)| items.contains(id))
                .map(|(_, item)| item.to_string())
                .collect(),
            texts: texts
                .into_iter()
                .filter(|(id, _)| has(id))
                .map(|(id, text)| MoreText { id, text })
                .collect(),
            is_fresh,
            seq,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn event(kind: &str, data: Value) -> Event {
        Event { seq: 1, topic: "agent:a".into(), kind: kind.into(), data }
    }

    #[test]
    fn what_an_agent_does_changes_only_its_own_item() {
        let doing = |text: &str| json!({ "kind": "edit", "text": text });
        let heard = |text: &str| event("agent.doing_changed", json!({ "doing": doing(text) }));
        let list = json!([{ "id": "b", "doing": null }, { "id": "a", "doing": null }]);
        let (mut agents, mut pending) = (Contents::new(list), Pending::default());
        agents.hear_doing(&heard("Editing a.ts"), &mut pending);
        let Update::Changed { ids: None, items, .. } = pending.take(&agents, true, 1) else { panic!("all") };
        let item: Value = serde_json::from_str(&items[0]).unwrap();
        assert_eq!((items.len(), item), (1, json!({ "id": "a", "doing": doing("Editing a.ts") })));
        agents.hear_doing(&heard("Editing a.ts"), &mut pending);
        assert!(pending.is_empty(), "nothing is different");

        let mut one = Contents::new(json!({ "id": "a", "doing": null }));
        one.hear_doing(&heard("Editing b.ts"), &mut pending);
        assert!(one.to_json().contains("Editing b.ts") && !pending.is_empty());
        for other in [json!([{ "id": "a" }]), json!({ "id": "b", "doing": null }), json!(7)] {
            let (mut other, mut pending) = (Contents::new(other), Pending::default());
            other.hear_doing(&heard("Editing b.ts"), &mut pending);
            assert!(pending.is_empty());
        }
    }

    /// Otherwise the app would put the text at the end of one that has it already.
    #[test]
    fn nothing_is_told_twice() {
        let (mut chat, mut pending) = (Contents::new(json!([])), Pending::default());
        let entry = |id: &str| json!({ "id": id, "content": { "text": "a" } });
        for id in ["one", "two"] {
            chat.hear(&event("entry.added", entry(id)), &mut pending);
        }
        pending.take(&chat, true, 2);
        let more = || event("entry.text", json!({ "id": "one", "text": "b" }));
        chat.hear(&more(), &mut pending);
        chat.hear(
            &event("entry.changed", json!({ "id": "one", "content": { "text": "ab" }, "ended_at_ms": 7 })),
            &mut pending,
        );
        let liked = json!({ "id": "one", "reactions": [{ "emoji": "👍" }] });
        chat.hear(&event("entry.reactions", liked.clone()), &mut pending);
        chat.hear(&event("entry.pinned", json!({ "id": "one", "pinned_at_ms": 9 })), &mut pending);
        chat.hear(&more(), &mut pending);
        let expected = Update::Changed {
            ids: None,
            items: vec![
                json!({ "id": "one", "content": { "text": "abb" }, "ended_at_ms": 7,
                    "reactions": liked["reactions"], "pinned_at_ms": 9 })
                .to_string(),
            ],
            texts: Vec::new(),
            is_fresh: true,
            seq: 5,
        };
        assert_eq!(pending.take(&chat, true, 5), expected);
        assert!(pending.is_empty());
    }

    #[test]
    fn lists_that_cannot_be_told_apart_come_as_a_whole() {
        for data in [json!([{ "id": "1" }, { "id": "1" }]), json!([1, 2]), json!({ "id": "1" }), json!(null)]
        {
            let (mut contents, mut pending) = (Contents::new(data.clone()), Pending::default());
            contents.replace(data.clone(), &mut pending);
            assert!(pending.is_empty());
            contents.replace(json!([[]]), &mut pending);
            let whole = Update::Whole { json: "[[]]".into(), is_fresh: false, seq: 0 };
            assert_eq!(pending.take(&contents, false, 0), whole, "{data}");
        }
    }
}
