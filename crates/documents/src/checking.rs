//! Whether a change that somebody sent is one that an editor makes. It is JSON, because Loro's own format can only be
//! looked at after Loro has used it, and Loro accepts some that later lose the whole document.

use huxflux_kernel::{Error, Result};
use loro::{
    ContainerID, ContainerType, ID, JsonChange, JsonOp, JsonOpContent, JsonSchema, JsonTextOp, LoroDoc,
    VersionVector,
};

use crate::{
    document::{Kind, Peer, TEXT},
    page_checking::{Made, check as check_page},
};

/// The most that one message with changes can have, in bytes.
pub const MOST_AT_ONCE: usize = 4 * 1024 * 1024;
const MOST_CHANGES: usize = 10_000;
/// Loro counts in `i32`. Somebody who writes for years doesn't get here.
const MOST_COUNTED: i32 = 1 << 30;

pub(crate) fn broken(why: &str) -> Error {
    Error::invalid("broken_change", format!("This change can't be used: {why}."))
}

/// Somebody else's changes are missing, or this one's earlier ones.
fn missing() -> Error {
    Error::conflict("changes_missing", "Changes before this one are missing. Open the document again.")
}

/// Returns what the peer has done after these changes.
pub(crate) fn check(doc: &LoroDoc, kind: Kind, json: &str, peer: Peer) -> Result<(JsonSchema, i32)> {
    if json.len() > MOST_AT_ONCE {
        return Err(Error::invalid("too_large", "Send less at once."));
    }
    let sent: JsonSchema = serde_json::from_str(json).map_err(|_| broken("it isn't the JSON of Loro"))?;
    if sent.schema_version != 1 || sent.peers.is_some() {
        return Err(broken("it has another form"));
    }
    if sent.changes.len() > MOST_CHANGES {
        return Err(broken("it has too many parts"));
    }
    let mut known = doc.oplog_vv();
    let mut next = counted(&known, peer);
    let mut made = Made::default();
    let mut lamports: Vec<(i32, u32)> = Vec::with_capacity(sent.changes.len());
    for (place, change) in sent.changes.iter().enumerate() {
        if change.id.peer != peer {
            return Err(Error::denied("not_yours", "These changes are in the name of somebody else."));
        }
        // The answer to the same changes may have been lost, so the first ones can be known already.
        let is_next = if place == 0 { change.id.counter <= next } else { change.id.counter == next };
        if !is_next || change.id.counter < 0 {
            return Err(missing());
        }
        let end = check_operations(doc, kind, &mut made, change)?;
        check_order(doc, &known, &lamports, change)?;
        lamports.push((change.id.counter, change.lamport));
        next = if place == 0 { end.max(next) } else { end };
        known.insert(peer, next);
    }
    Ok((sent, next))
}

pub(crate) fn counted(version: &VersionVector, peer: Peer) -> i32 {
    version.get(&peer).copied().unwrap_or(0)
}

/// It says itself what it comes after, and everybody sorts by that.
fn check_order(doc: &LoroDoc, known: &VersionVector, own: &[(i32, u32)], change: &JsonChange) -> Result<()> {
    if change.msg.is_some() {
        return Err(broken("it has a message"));
    }
    let mut expected = 0;
    for dep in &change.deps {
        if dep.counter < 0 || dep.counter >= counted(known, dep.peer) {
            return Err(missing());
        }
        let in_this = own.iter().rev().find(|(start, _)| dep.peer == change.id.peer && *start <= dep.counter);
        let (start, lamport) = match in_this {
            Some(found) => *found,
            None => {
                doc.get_change(*dep).map(|known| (known.id.counter, known.lamport)).ok_or_else(missing)?
            }
        };
        let steps = u32::try_from(dep.counter - start).map_err(|_| broken("its order is wrong"))?;
        expected = expected.max(lamport.saturating_add(steps).saturating_add(1));
    }
    let follows_itself = change.id.counter == 0
        || change.deps.iter().any(|dep| dep.peer == change.id.peer)
        || includes(doc, &change.deps, ID::new(change.id.peer, change.id.counter - 1));
    if change.lamport != expected || !follows_itself || change.deps.len() > 1_000 {
        return Err(broken("its order is wrong"));
    }
    Ok(())
}

/// Whether one of these came after that one.
fn includes(doc: &LoroDoc, deps: &[ID], earlier: ID) -> bool {
    let Ok(version) = doc.try_frontiers_to_vv(&deps.to_vec().into()) else { return false };
    version.is_some_and(|version| counted(&version, earlier.peer) > earlier.counter)
}

fn check_operations(doc: &LoroDoc, kind: Kind, made: &mut Made, change: &JsonChange) -> Result<i32> {
    let mut next = change.id.counter;
    for operation in &change.ops {
        if operation.counter != next {
            return Err(broken("its parts aren't in order"));
        }
        let length = match kind {
            Kind::Markdown => check_operation(operation)?,
            Kind::Html => check_page(doc, made, change.id.peer, operation)?,
        };
        next = i32::try_from(length)
            .ok()
            .and_then(|length| next.checked_add(length))
            .filter(|next| *next < MOST_COUNTED)
            .ok_or_else(|| broken("it is too long"))?;
    }
    if next == change.id.counter { Err(broken("it is empty")) } else { Ok(next) }
}

/// Returns how much it counts.
fn check_operation(JsonOp { content, container, .. }: &JsonOp) -> Result<usize> {
    let ContainerID::Root { name, container_type: ContainerType::Text } = container else {
        return Err(broken("it is about something that a document doesn't have"));
    };
    if &**name != TEXT {
        return Err(broken("it is about something that a document doesn't have"));
    }
    match content {
        JsonOpContent::Text(operation) => check_text(operation),
        _ => Err(broken("an editor doesn't do this")),
    }
}

/// Returns how much it counts.
pub(crate) fn check_text(operation: &JsonTextOp) -> Result<usize> {
    match operation {
        JsonTextOp::Insert { text, .. } if !text.is_empty() && !text.contains('\0') => {
            Ok(text.chars().count())
        }
        // One that goes backwards has a negative length.
        JsonTextOp::Delete { pos, len, start_id } if *len != 0 && *pos >= 0 => {
            let length = i32::try_from(len.unsigned_abs()).map_err(|_| broken("it is too long"))?;
            let is_there = start_id.counter >= 0 && start_id.counter.checked_add(length).is_some();
            let fits = *len > 0 || pos.checked_sub(length).is_some_and(|start| start >= -1);
            if is_there && fits {
                Ok(length.unsigned_abs() as usize)
            } else {
                Err(broken("it removes something that isn't there"))
            }
        }
        _ => Err(broken("an editor doesn't do this")),
    }
}
