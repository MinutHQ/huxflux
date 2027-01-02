//! A copy of an agent has its conversation until some moment, and goes its own way from there.

use std::collections::{BTreeMap, BTreeSet};

use huxflux_files::{Who, use_file};
use huxflux_kernel::{AgentId, EntryId, ErrorKind, FileHash, MachineId, Result, TurnId};
use huxflux_protocol::{Attachment, ItemKind};
use huxflux_store::Tx;
use serde::Deserialize;
use serde_json::{Value, json};
use utoipa::ToSchema;

use crate::{
    agents_copies_store, agents_emoji_store, agents_entry_store, agents_harness_store,
    agents_model::AgentRecord,
    agents_pins_store, agents_store,
    agents_versions::{PastTurn, session_at_the_end},
    agents_versions_store,
};

/// Tells the agent and the user that the conversation before it was copied.
pub(crate) const COPIED: &str = ItemKind::Copied.as_str();

#[derive(Clone, Debug, Default, Deserialize, ToSchema)]
pub struct NewCopy {
    /// Leaves out this message and everything after it. Without this and `after`, only a turn that still runs is left
    /// out.
    pub before: Option<EntryId>,
    /// In place of `before`: keeps this entry, with the whole turn that it is in, and leaves out everything after that.
    /// An agent can't go on from the middle of a turn. Fails with `turn_running` while the turn still runs.
    pub after: Option<EntryId>,
    /// Whether it starts with the files of that moment. Otherwise it starts anew, like any other worker.
    pub files: bool,
    pub name: Option<String>,
}

/// `past` are the turns to copy, oldest first. `folder` is where the original works.
pub(crate) fn copy_conversation(
    tx: &mut Tx<'_>,
    from: &AgentRecord,
    to: &AgentRecord,
    past: &[PastTurn],
    (folder, files): (Option<&str>, bool),
) -> Result<()> {
    let turns: BTreeMap<TurnId, TurnId> = past.iter().map(|turn| (turn.id, TurnId::generate())).collect();
    let mut sent = agents_copies_store::messages(tx.connection(), from.id)?;
    sent.retain(|(_, turn)| turns.contains_key(turn));
    let messages: BTreeMap<EntryId, EntryId> =
        sent.iter().map(|(message, _)| (*message, EntryId::generate())).collect();
    for turn in past {
        let Some(new) = turns.get(&turn.id) else { continue };
        // Missing if the same message was sent again in a turn that isn't copied.
        let message = messages.get(&turn.message).unwrap_or(&turn.message);
        agents_copies_store::copy_turn(tx.connection(), turn.id, *new, to.id, *message)?;
    }
    for (message, turn) in &sent {
        if let (Some(new), Some(turn)) = (messages.get(message), turns.get(turn)) {
            copy_message(tx, *message, *new, to, *turn)?;
        }
    }
    let mut same = BTreeMap::new();
    for entry in agents_entry_store::entries_since(tx.connection(), from.id, 0, None)? {
        let Some(turn) = turns.get(&entry.turn) else { continue };
        let is_message = entry.kind == ItemKind::Message.as_str();
        let id = if is_message { messages.get(&entry.id).copied() } else { Some(EntryId::generate()) };
        let Some(id) = id else { continue };
        let content = (!is_message).then_some(&entry.content);
        agents_entry_store::add_entry(
            tx.connection(),
            entry.at_ms,
            (to.id, *turn),
            id,
            &entry.kind,
            content,
        )?;
        same.insert(entry.id, id);
        if !entry.reactions.is_empty() {
            agents_emoji_store::copy(tx.connection(), entry.id, (to.id, id))?;
        }
        if let Some(at_ms) = entry.pinned_at_ms {
            agents_pins_store::add(tx.connection(), to.id, id, at_ms)?;
        }
        if entry.ended_at_ms.is_some() {
            agents_entry_store::save_end(tx.connection(), id, entry.ended_at_ms)?;
        }
        for hash in shown_files(&entry.content).into_iter().filter(|_| !is_message) {
            keep(tx, hash, &[], id)?;
        }
    }
    for new in messages.values() {
        agents_copies_store::answer_copies(tx.connection(), *new, &same)?;
    }
    if let Some(first) = turns.values().next() {
        let content = json!({ "from": from.id, "folder": folder, "files": files });
        // In the first turn, so that it stays when the user goes back in the copy.
        let id = EntryId::generate();
        agents_entry_store::add_entry(
            tx.connection(),
            Some(tx.now().as_millisecond()),
            (to.id, *first),
            id,
            COPIED,
            Some(&content),
        )?;
    }
    copy_harnesses(tx, from.id, to.id)
}

/// A session of the original is never used itself, because both would write into it.
fn copy_harnesses(tx: &Tx<'_>, from: AgentId, to: AgentId) -> Result<()> {
    agents_copies_store::copy_harnesses(tx.connection(), from, to)?;
    let turns = agents_versions_store::turns(tx.connection(), to)?;
    let all: BTreeSet<TurnId> = turns.iter().map(|turn| turn.id).collect();
    let seats: BTreeSet<_> = turns.iter().map(|turn| &turn.seat).collect();
    for seat in seats {
        let session = session_at_the_end(&turns, &all, seat);
        agents_harness_store::save_session(tx.connection(), to, seat, &session)?;
    }
    Ok(())
}

fn copy_message(tx: &mut Tx<'_>, id: EntryId, new: EntryId, to: &AgentRecord, turn: TurnId) -> Result<()> {
    agents_copies_store::copy_message(tx.connection(), id, new, to.id, turn)?;
    let files = agents_store::message(tx.connection(), id)?.map(|message| message.files);
    for Attachment { hash, .. } in files.unwrap_or_default() {
        keep(tx, hash, &[to.machine], new)?;
    }
    Ok(())
}

/// A new machine gets everything that belongs to the conversation.
pub(crate) fn let_read(tx: &mut Tx<'_>, agent: AgentId, machine: MachineId) -> Result<()> {
    for (id, _) in agents_copies_store::messages(tx.connection(), agent)? {
        let files = agents_store::message(tx.connection(), id)?.map(|message| message.files);
        for Attachment { hash, .. } in files.unwrap_or_default() {
            keep(tx, hash, &[machine], id)?;
        }
    }
    for entry in agents_entry_store::entries_since(tx.connection(), agent, 0, None)? {
        for hash in
            shown_files(&entry.content).into_iter().filter(|_| entry.kind != ItemKind::Message.as_str())
        {
            keep(tx, hash, &[machine], entry.id)?;
        }
    }
    Ok(())
}

/// So that a file stays for as long as the copy needs it.
fn keep(tx: &mut Tx<'_>, hash: FileHash, machines: &[MachineId], used_by: EntryId) -> Result<()> {
    let readers: Vec<Who> = machines.iter().copied().map(Who::Machine).chain([Who::User]).collect();
    match use_file(tx, Who::User, hash, &readers, &used_by.to_string()) {
        // It was cleaned up. The conversation is still worth copying.
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
        kept => kept.map(drop),
    }
}

/// Images that were moved to the file storage.
fn shown_files(content: &Value) -> Vec<FileHash> {
    match content {
        Value::Array(items) => items.iter().flat_map(shown_files).collect(),
        Value::Object(fields) => {
            let own = content
                .pointer("/file/hash")
                .filter(|_| content.get("type").is_some_and(|kind| kind == "image"));
            let own = own.and_then(|hash| serde_json::from_value(hash.clone()).ok());
            own.into_iter().chain(fields.values().flat_map(shown_files)).collect()
        }
        _ => Vec::new(),
    }
}

/// What the agent gets to read about it. The original's folder is all over the conversation.
pub(crate) fn explain(content: &Value) -> String {
    let folder = content.get("folder").and_then(Value::as_str);
    let place = folder.map_or_else(String::new, |folder| format!(" in {folder}"));
    let has_files = content.get("files") == Some(&Value::Bool(true));
    if content.get("gone") == Some(&Value::Bool(true)) {
        let files = if has_files {
            "Your files are back as they were, but ignored ones, such as installed packages, can be missing."
        } else {
            "Your files could not be saved. You start from what was sent to the repository's origin, so check what is \
             missing."
        };
        return format!(
            "The place where you worked{place} until here is gone, and the programs that ran there have ended. You \
             are in a new one now, in your current folder. {files}"
        );
    }
    if content.get("from").is_none_or(Value::is_null) {
        return format!(
            "The conversation up to here is from an earlier version of Huxflux, where you worked{place}. You are \
             in a new folder now. Work only there."
        );
    }
    let files = if has_files {
        "You have your own copy of the files"
    } else {
        "You start without its changes to the files,"
    };
    format!(
        "The conversation up to here was copied from another worker, who still works{place}. {files} in your \
         current folder. Work only there."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agent_learns_which_folder_is_not_its_own() {
        let expected = "The conversation up to here was copied from another worker, who still works in /w/1. \
                        You have your own copy of the files in your current folder. Work only there.";
        assert_eq!(explain(&json!({ "from": "agt_1", "folder": "/w/1", "files": true })), expected);
        let expected = "The conversation up to here was copied from another worker, who still works. \
                        You start without its changes to the files, in your current folder. Work only there.";
        assert_eq!(explain(&json!({ "from": "agt_1", "folder": null, "files": false })), expected);
        let expected = "The conversation up to here is from an earlier version of Huxflux, where you worked in \
                        /w/1. You are in a new folder now. Work only there.";
        assert_eq!(explain(&json!({ "from": null, "folder": "/w/1" })), expected);
        for (files, expected) in [(true, "back as they were"), (false, "could not be saved")] {
            let gone = explain(&json!({ "from": null, "folder": "/w/1", "files": files, "gone": true }));
            assert!(gone.contains("worked in /w/1 until here is gone") && gone.contains(expected), "{gone}");
        }
    }

    #[test]
    fn images_are_found_wherever_they_are() {
        let hash = FileHash::of(b"image");
        let image = json!({ "type": "image", "file": { "hash": hash } });
        let content =
            json!({ "content": [{ "type": "content", "content": image }, { "file": { "hash": "x" } }] });
        assert_eq!(shown_files(&content), [hash]);
    }
}
