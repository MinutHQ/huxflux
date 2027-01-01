//! Puts what changed between two versions of a page into the one that people are editing. It compares parts, so that
//! something that was moved is still the same part, with everything that others do in it.

use std::collections::{HashMap, HashSet};

use huxflux_kernel::Result;
use loro::{LoroDoc, LoroTree, TreeID, TreeParentId};

use crate::{
    difference::edits,
    page_document::{
        BEFORE, CLOSE, FIXED, OPEN, WORDS, around, fill, text_around, tree, write_words, written,
    },
    page_nodes::{Node, matched, nodes_now, nodes_of},
    page_parts::page,
    page_tag::{Changes, changed},
};

/// Which of these numbers stay in order if the fewest are taken out.
fn in_order(numbers: &[usize]) -> HashSet<usize> {
    // The best row that ends at each place: its length, and the place before.
    let mut best: Vec<(usize, Option<usize>)> = Vec::with_capacity(numbers.len());
    for (place, number) in numbers.iter().enumerate() {
        let before = numbers.iter().take(place).zip(&best).enumerate();
        let longest =
            before.filter(|(_, (other, _))| *other < number).map(|(at, (_, (length, _)))| (*length, at));
        let found = longest.max_by_key(|(length, at)| (*length, usize::MAX - at));
        best.push(found.map_or((1, None), |(length, at)| (length + 1, Some(at))));
    }
    let mut last =
        best.iter().enumerate().max_by_key(|(at, (length, _))| (*length, usize::MAX - at)).map(|(at, _)| at);
    let mut all = HashSet::new();
    while let Some(place) = last {
        all.extend(numbers.get(place));
        last = best.get(place).and_then(|(_, before)| *before);
    }
    all
}

struct Merge<'a> {
    tree: LoroTree,
    base: &'a [Node],
    theirs: &'a [Node],
    ours: &'a [Node],
    /// From theirs to the base, and from there to ours.
    was: HashMap<usize, usize>,
    is: HashMap<usize, usize>,
}

/// Adds what is different between two versions of the file.
pub(crate) fn merge(doc: &LoroDoc, base: &str, new: &str) -> Result<()> {
    let is_untouched = written(doc) == base;
    let (before, after) = (page(base), page(new));
    let tree = tree(doc);
    tree.enable_fractional_index(0);
    let (base_nodes, theirs, ours) = (nodes_of(&before.parts), nodes_of(&after.parts), nodes_now(&tree));
    let was = matched(&base_nodes, &theirs);
    let is = matched(&ours, &base_nodes);
    let merge = Merge { tree: tree.clone(), base: &base_nodes, theirs: &theirs, ours: &ours, was, is };
    merge.children(0, TreeParentId::Root)?;
    merge.remove()?;
    let (head, tail) = text_around(doc);
    if (&before.head, &before.tail) != (&after.head, &after.tail) {
        let either = |ours: String, before: &String, after: &String| {
            if before == after { ours } else { after.clone() }
        };
        let (head, tail) = (either(head, &before.head, &after.head), either(tail, &before.tail, &after.tail));
        around(doc, &crate::page_parts::Page { head, parts: Vec::new(), tail })?;
    }
    if is_untouched && written(doc) != new {
        // Nobody has changed anything, so nothing is lost by starting again.
        for part in tree.children(TreeParentId::Root).unwrap_or_default() {
            tree.delete(part)?;
        }
        fill(doc, new)?;
    }
    Ok(())
}

impl Merge<'_> {
    fn ours_of(&self, theirs: usize) -> Option<&Node> {
        self.ours.get(*self.is.get(self.was.get(&theirs)?)?)
    }

    fn children(&self, parent: usize, place: TreeParentId) -> Result<()> {
        let Some(node) = self.theirs.get(parent) else { return Ok(()) };
        // Who is still in the same element as before, and in the same order.
        let stays = |child: &usize| {
            let was = *self.was.get(child)?;
            (self.was.get(&parent) == Some(&self.base.get(was)?.parent)).then_some(was)
        };
        let order: Vec<_> = node.children.iter().filter_map(stays).collect();
        let stays_put = in_order(&order);
        let mut last = None;
        for child in &node.children {
            let Some(theirs) = self.theirs.get(*child) else { continue };
            let id = match (self.was.get(child), self.ours_of(*child)) {
                (Some(was), Some(ours)) => {
                    let Some(id) = ours.id else { continue };
                    let is_moved = stays(child).is_none() || !stays_put.contains(was);
                    if is_moved {
                        self.put_after(id, place, last)?;
                    }
                    if let Some(base) = self.base.get(*was) {
                        self.update(id, base, theirs, ours)?;
                    }
                    id
                }
                // Somebody has removed it, and that stays so.
                (Some(_), None) => continue,
                (None, _) => {
                    let id = self.tree.create(place)?;
                    self.put_after(id, place, last)?;
                    self.fill(id, theirs)?;
                    id
                }
            };
            self.children(*child, TreeParentId::Node(id))?;
            // Somebody can have moved it somewhere else.
            if self.tree.parent(id) == Some(place) {
                last = Some(id);
            }
        }
        Ok(())
    }

    fn put_after(&self, id: TreeID, parent: TreeParentId, last: Option<TreeID>) -> Result<()> {
        // It can't go into itself. Somebody has put the other one in there.
        if is_within(&self.tree, parent, id) {
            return Ok(());
        }
        match last {
            Some(last) => self.tree.mov_after(id, last)?,
            None => self.tree.mov_to(id, parent, 0)?,
        }
        Ok(())
    }

    fn fill(&self, id: TreeID, node: &Node) -> Result<()> {
        let about = self.tree.get_meta(id)?;
        for (key, value) in [(BEFORE, &node.before), (OPEN, &node.open), (CLOSE, &node.close)] {
            if !value.is_empty() {
                about.insert(key, value.as_str())?;
            }
        }
        if let Some(fixed) = &node.fixed {
            about.insert(FIXED, fixed.as_str())?;
        }
        if let Some(words) = &node.words {
            write_words(&about, words)?;
        }
        Ok(())
    }

    fn update(&self, id: TreeID, base: &Node, theirs: &Node, ours: &Node) -> Result<()> {
        let about = self.tree.get_meta(id)?;
        for (key, before, after) in [
            (BEFORE, &base.before, &theirs.before),
            (OPEN, &base.open, &theirs.open),
            (CLOSE, &base.close, &theirs.close),
        ] {
            if before != after {
                about.insert(key, after.as_str())?;
            }
        }
        if base.open != theirs.open {
            // What people changed before this version is in their tag already, or they have changed it again.
            for (key, value) in &ours.changes {
                let one = Changes::from([(key.clone(), value.clone())]);
                if changed(&base.open, &one) == base.open {
                    about.delete(key)?;
                }
            }
        }
        if base.fixed != theirs.fixed
            && ours.fixed == base.fixed
            && let Some(fixed) = &theirs.fixed
        {
            about.insert(FIXED, fixed.as_str())?;
        }
        let words = (&base.words, &ours.words, &theirs.words, &ours.text);
        if let (Some(base), Some(now), Some(theirs), Some(text)) = words {
            debug_assert!(about.get(WORDS).is_some(), "it has a text");
            for edit in edits(base, now, theirs) {
                if !edit.at.is_empty() {
                    text.delete(edit.at.start, edit.at.len())?;
                }
                if !edit.text.is_empty() {
                    text.insert(edit.at.start, &edit.text)?;
                }
            }
        }
        Ok(())
    }

    /// Takes out what isn't in their version any more, unless somebody has changed it meanwhile.
    fn remove(&self) -> Result<()> {
        let kept: HashSet<_> = self.was.values().collect();
        for (place, base) in self.base.iter().enumerate() {
            let Some(ours) = self.is.get(&place).and_then(|ours| self.ours.get(*ours)) else { continue };
            let Some(id) = ours.id.filter(|_| !kept.contains(&place) && ours.hash == base.hash) else {
                continue;
            };
            if !self.tree.is_node_deleted(&id).unwrap_or(true) {
                self.tree.delete(id)?;
            }
        }
        Ok(())
    }
}

fn is_within(tree: &LoroTree, mut place: TreeParentId, other: TreeID) -> bool {
    while let TreeParentId::Node(id) = place {
        if id == other {
            return true;
        }
        match tree.parent(id) {
            Some(parent) => place = parent,
            None => return false,
        }
    }
    false
}
