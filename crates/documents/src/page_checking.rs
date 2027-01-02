//! Whether an operation is one that an editor of pages does. Everything else is the same as for a text.

use std::collections::HashSet;

use huxflux_kernel::{Error, Result};
use loro::{
    ContainerID, ContainerType, JsonMapOp, JsonOp, JsonOpContent, JsonTreeOp, LoroDoc, LoroValue, TreeID,
};

use crate::{
    checking::{broken, check_text},
    page_document::{BEFORE, CLOSE, FIXED, OPEN, TREE, WORDS, tree},
    page_parts::{is_fixed, is_trivia},
    page_source::{is_void, split_close},
    page_tag::{end_name, is_change, name_of},
};

/// Each place between two others is a little longer. After this, a part has to be put somewhere else first.
const LONGEST_PLACE: usize = 2_000;
/// Each one that Loro makes ends like this, and it fails with others.
const END_OF_PLACE: u8 = 128;

/// What was made in the changes that are looked at now.
#[derive(Default)]
pub(crate) struct Made {
    parts: HashSet<TreeID>,
    texts: HashSet<ContainerID>,
}

fn strange() -> Error {
    broken("it is about something that a page doesn't have")
}

/// Returns how much it counts. `own` is who did it, as the first number of everything that it makes.
pub(crate) fn check(doc: &LoroDoc, made: &mut Made, peer: u64, operation: &JsonOp) -> Result<usize> {
    let JsonOp { content, container, counter } = operation;
    match (container, content) {
        (ContainerID::Root { name, container_type: ContainerType::Tree }, JsonOpContent::Tree(operation))
            if &**name == TREE =>
        {
            check_tree(doc, made, TreeID { peer, counter: *counter }, operation)?;
            Ok(1)
        }
        (
            ContainerID::Normal { peer: by, counter: of, container_type: ContainerType::Map },
            JsonOpContent::Map(operation),
        ) => {
            let part = TreeID { peer: *by, counter: *of };
            let is_new = made.parts.contains(&part);
            if !is_new && !tree(doc).contains(part) {
                return Err(strange());
            }
            check_map(
                made,
                ContainerID::new_normal(loro::ID::new(peer, *counter), ContainerType::Text),
                is_new,
                operation,
            )?;
            Ok(1)
        }
        (ContainerID::Normal { container_type: ContainerType::Text, .. }, JsonOpContent::Text(operation))
            if made.texts.contains(container) || doc.has_container(container) =>
        {
            check_text(operation)
        }
        _ => Err(strange()),
    }
}

fn check_tree(doc: &LoroDoc, made: &mut Made, next: TreeID, operation: &JsonTreeOp) -> Result<()> {
    let is_there = |made: &Made, part: &TreeID| made.parts.contains(part) || tree(doc).contains(*part);
    let (target, parent, place) = match operation {
        JsonTreeOp::Create { target, parent, fractional_index } => {
            if *target != next {
                return Err(strange());
            }
            (target, parent, fractional_index)
        }
        JsonTreeOp::Move { target, parent, fractional_index } if is_there(made, target) => {
            (target, parent, fractional_index)
        }
        JsonTreeOp::Delete { target } if is_there(made, target) => return Ok(()),
        _ => return Err(strange()),
    };
    if parent.as_ref().is_some_and(|parent| !is_there(made, parent) || parent == target) {
        return Err(strange());
    }
    let place = place.as_bytes();
    if place.len() > LONGEST_PLACE || place.last() != Some(&END_OF_PLACE) {
        return Err(broken("its place is wrong"));
    }
    if matches!(operation, JsonTreeOp::Create { .. }) {
        made.parts.insert(*target);
    }
    Ok(())
}

fn check_map(made: &mut Made, text: ContainerID, is_new: bool, operation: &JsonMapOp) -> Result<()> {
    let (key, value) = match operation {
        JsonMapOp::Insert { key, value } => (&**key, value.clone()),
        // It happens when somebody takes something back.
        JsonMapOp::Delete { key } => {
            let is_known = [BEFORE, OPEN, CLOSE, FIXED, WORDS].contains(&&**key) || is_change(key, None);
            return if is_known { Ok(()) } else { Err(strange()) };
        }
    };
    let is_right = match (key, value) {
        (WORDS, LoroValue::Container(id)) if is_new && id == text => {
            made.texts.insert(text);
            true
        }
        (BEFORE, LoroValue::String(value)) => is_trivia(&value),
        (OPEN, LoroValue::String(value)) => name_of(&value).is_some_and(|name| !is_fixed(&name)),
        (CLOSE, LoroValue::String(value)) => is_close(&value),
        // Any of it can come back when somebody takes back that it was removed.
        (FIXED, LoroValue::String(_)) => is_new,
        (_, LoroValue::Bool(false)) => is_change(key, None),
        (_, LoroValue::String(value)) => is_change(key, Some(&value)),
        _ => false,
    };
    if is_right { Ok(()) } else { Err(strange()) }
}

fn is_close(source: &str) -> bool {
    if is_trivia(source) {
        return true;
    }
    let (before, end) = split_close(source);
    is_trivia(before) && end_name(end).is_some_and(|name| !is_void(&name) && !is_fixed(&name))
}
