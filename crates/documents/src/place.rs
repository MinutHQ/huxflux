//! Where something was changed, in the form in which editors say where their cursor is.

use base64::{Engine, prelude::BASE64_STANDARD as BASE64};
use huxflux_kernel::Result;
use loro::{
    Container, ContainerID, ContainerType, Frontiers, LoroDoc, LoroText, TextDelta, TreeExternalDiff,
    cursor::Side, event::Diff,
};

use crate::document::Kind;

/// Behind the newest words, or the newest block of a page if it has none. `None` if nothing is left to point at.
pub(crate) fn changed(doc: &LoroDoc, kind: Kind, before: &Frontiers) -> Result<Option<String>> {
    let changes = doc.diff(before, &doc.oplog_frontiers())?;
    let mut block = None;
    let mut words = None;
    for (id, change) in changes.iter() {
        match change {
            Diff::Text(delta) => {
                let Some(Container::Text(text)) = doc.get_container(id.clone()) else { continue };
                let Some(ends) = ends(&text, last(delta)) else { continue };
                words = match kind {
                    Kind::Markdown => Some(ends.join(".")),
                    Kind::Html => block_of(doc, id).map(|block| format!("{block}~{}", ends.join("~"))),
                }
                .or(words);
            }
            Diff::Map(_) => block = block_named(id).or(block),
            Diff::Tree(tree) => {
                for one in &tree.diff {
                    if !matches!(one.action, TreeExternalDiff::Delete { .. }) {
                        block = Some(one.target.to_string());
                    }
                }
            }
            _ => {}
        }
    }
    Ok(words.or(block))
}

/// Where the last change ends.
fn last(delta: &[TextDelta]) -> usize {
    let (mut at, mut found) = (0, 0);
    for part in delta {
        match part {
            TextDelta::Retain { retain, .. } => at += retain,
            TextDelta::Insert { insert, .. } => {
                at += insert.chars().count();
                found = at;
            }
            TextDelta::Delete { .. } => found = at,
        }
    }
    found
}

/// Editors give both ends of what is selected. Here they are the same.
fn ends(text: &LoroText, at: usize) -> Option<[String; 2]> {
    let end = BASE64.encode(text.get_cursor(at, Side::Middle)?.encode());
    Some([end.clone(), end])
}

/// What a block of a page knows about itself has the block's own ID.
fn block_named(id: &ContainerID) -> Option<String> {
    match id {
        ContainerID::Normal { peer, counter, container_type: ContainerType::Map } => {
            Some(format!("{counter}@{peer}"))
        }
        _ => None,
    }
}

fn block_of(doc: &LoroDoc, words: &ContainerID) -> Option<String> {
    let path = doc.get_path_to_container(words)?;
    path.iter().rev().find_map(|(id, _)| block_named(id))
}
