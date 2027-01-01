//! Keeps a page as a tree, in which each part can be moved as a whole while others change what is in it.

use huxflux_kernel::{Error, Result};
use loro::{LoroDoc, LoroMap, LoroText, LoroTree, LoroValue, TreeID, TreeParentId, ValueOrContainer};

use crate::{
    page_parts::{Body, Inside, Page, Part, is_contained, page},
    page_source::{closed, end, split_close},
    page_tag::{Changes, changed, end_name, name_of},
};

/// Where a document has its parts. Editors use the same names, here and below.
pub(crate) const TREE: &str = "page";
/// The part of the file before what people see, and the one after it. Only the hub changes it.
const AROUND: &str = "around";
const HEAD: &str = "head";
const TAIL: &str = "tail";
/// Space and comments before a part.
pub(crate) const BEFORE: &str = "b";
pub(crate) const OPEN: &str = "o";
pub(crate) const CLOSE: &str = "c";
/// What can't be changed by hand, as a whole.
pub(crate) const FIXED: &str = "x";
/// The text of a part, as HTML.
pub(crate) const WORDS: &str = "t";

/// So that a page opens quickly everywhere.
const MOST_PARTS: usize = 20_000;

/// One part as it is now.
#[derive(Default)]
pub(crate) struct Now {
    pub(crate) before: String,
    pub(crate) open: String,
    pub(crate) close: String,
    pub(crate) fixed: Option<String>,
    pub(crate) text: Option<LoroText>,
    pub(crate) changes: Changes,
}

pub(crate) fn tree(doc: &LoroDoc) -> LoroTree {
    doc.get_tree(TREE)
}

/// Starts with a file.
pub(crate) fn fill(doc: &LoroDoc, source: &str) -> Result<()> {
    let page = page(source);
    if page.count() > MOST_PARTS {
        return Err(Error::invalid("too_large_to_edit", "This page has too many parts to edit it together."));
    }
    let tree = tree(doc);
    tree.enable_fractional_index(0);
    around(doc, &page)?;
    add_all(&tree, TreeParentId::Root, &page.parts)?;
    if written(doc) == source {
        return Ok(());
    }
    Err(Error::invalid(
        "cannot_be_edited",
        "This page is written in a way that can only be changed as a file.",
    ))
}

pub(crate) fn around(doc: &LoroDoc, page: &Page) -> Result<()> {
    let around = doc.get_map(AROUND);
    around.insert(HEAD, page.head.as_str())?;
    around.insert(TAIL, page.tail.as_str())?;
    Ok(())
}

pub(crate) fn add_all(tree: &LoroTree, parent: TreeParentId, parts: &[Part]) -> Result<()> {
    for part in parts {
        let id = tree.create(parent)?;
        put(tree, id, part)?;
    }
    Ok(())
}

/// Puts a part with everything in it into a new place of the tree.
pub(crate) fn put(tree: &LoroTree, id: TreeID, part: &Part) -> Result<()> {
    let about = tree.get_meta(id)?;
    if !part.before.is_empty() {
        about.insert(BEFORE, part.before.as_str())?;
    }
    match &part.body {
        Body::Fixed(source) => about.insert(FIXED, source.as_str())?,
        Body::Words(words) => write_words(&about, words)?,
        Body::Element { open, close, inside } => {
            about.insert(OPEN, open.as_str())?;
            if !close.is_empty() {
                about.insert(CLOSE, close.as_str())?;
            }
            match inside {
                Inside::Words(words) => write_words(&about, words)?,
                Inside::Parts(parts) => add_all(tree, TreeParentId::Node(id), parts)?,
            }
        }
    }
    Ok(())
}

pub(crate) fn write_words(about: &LoroMap, words: &str) -> Result<()> {
    about.insert_container(WORDS, LoroText::new())?.insert(0, words)?;
    Ok(())
}

pub(crate) fn now(tree: &LoroTree, id: TreeID) -> Now {
    let mut now = Now::default();
    let Ok(about) = tree.get_meta(id) else { return now };
    about.for_each(|key, value| match value {
        ValueOrContainer::Value(LoroValue::String(value)) => {
            let value = value.to_string();
            match key {
                BEFORE => now.before = value,
                OPEN => now.open = value,
                CLOSE => now.close = value,
                FIXED => now.fixed = Some(value),
                _ => drop(now.changes.insert(key.to_owned(), Some(value))),
            }
        }
        ValueOrContainer::Value(LoroValue::Bool(false)) => drop(now.changes.insert(key.to_owned(), None)),
        ValueOrContainer::Container(loro::Container::Text(text)) if key == WORDS => now.text = Some(text),
        _ => {}
    });
    now
}

impl Now {
    pub(crate) fn start_tag(&self) -> String {
        if self.changes.is_empty() { self.open.clone() } else { changed(&self.open, &self.changes) }
    }

    /// Two people can have changed what it is at the same time, and then it is what its start says.
    fn end_tag(&self) -> String {
        let (space, tag) = split_close(&self.close);
        let Some(end_name) = end_name(tag) else { return self.close.clone() };
        let name = name_of(&self.open).unwrap_or_default();
        if name == end_name {
            return self.close.clone();
        }
        let mut whole = space.to_owned();
        if !name.is_empty() {
            end(&mut whole, &name);
        }
        whole
    }

    pub(crate) fn words(&self) -> Option<String> {
        self.text.as_ref().map(LoroText::to_string)
    }
}

enum Step {
    Part(TreeID),
    End(String),
}

/// The source of one part, or of all of them. It doesn't call itself, because somebody could nest them endlessly.
pub(crate) fn write(tree: &LoroTree, parts: Vec<TreeID>, whole: &mut String) {
    let mut steps: Vec<_> = parts.into_iter().rev().map(Step::Part).collect();
    while let Some(step) = steps.pop() {
        let id = match step {
            Step::Part(id) => id,
            Step::End(close) => {
                whole.push_str(&close);
                continue;
            }
        };
        let now = now(tree, id);
        whole.push_str(&now.before);
        if let Some(fixed) = &now.fixed {
            whole.push_str(fixed);
            continue;
        }
        whole.push_str(&now.start_tag());
        if let Some(words) = now.words() {
            if is_contained(&words) {
                whole.push_str(&words);
            } else {
                whole.push_str(&closed(&words));
            }
        }
        steps.push(Step::End(now.end_tag()));
        steps.extend(tree.children(id).unwrap_or_default().into_iter().rev().map(Step::Part));
    }
}

pub(crate) fn text_around(doc: &LoroDoc) -> (String, String) {
    let around = doc.get_map(AROUND);
    let text = |name| match around.get(name) {
        Some(ValueOrContainer::Value(LoroValue::String(text))) => text.to_string(),
        _ => String::new(),
    };
    (text(HEAD), text(TAIL))
}

/// The content of the file.
pub(crate) fn written(doc: &LoroDoc) -> String {
    let (mut whole, tail) = text_around(doc);
    let tree = tree(doc);
    write(&tree, tree.children(TreeParentId::Root).unwrap_or_default(), &mut whole);
    whole + &tail
}
