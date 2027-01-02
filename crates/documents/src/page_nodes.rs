//! The parts of a page with what is needed to compare them, and which part of one version is which of another.

use std::{
    collections::{HashMap, HashSet},
    hash::{DefaultHasher, Hash, Hasher},
};

use loro::{LoroText, LoroTree, TreeID, TreeParentId};
use similar::{Algorithm, DiffOp, capture_diff_slices_deadline};
use web_time::Instant;

use crate::{
    difference::{PATIENCE, alike},
    page_document::now,
    page_parts::{Body, Inside, Part},
    page_tag::Changes,
};

/// Enough to tell which of several parts is most like another one.
const LOOKED_AT: usize = 2_000;

/// A part of any of the three pages.
#[derive(Default)]
pub(crate) struct Node {
    pub(crate) before: String,
    pub(crate) open: String,
    pub(crate) close: String,
    pub(crate) fixed: Option<String>,
    pub(crate) words: Option<String>,
    /// Of all of it, without the space before it.
    pub(crate) hash: u64,
    /// How it begins.
    start: String,
    pub(crate) parent: usize,
    pub(crate) children: Vec<usize>,
    /// Only in the page that is being edited.
    pub(crate) id: Option<TreeID>,
    pub(crate) text: Option<LoroText>,
    pub(crate) changes: Changes,
}

/// The first one is the page itself.
pub(crate) type Nodes = Vec<Node>;

impl Node {
    fn is_like(&self, other: &Self) -> bool {
        self.fixed.is_some() == other.fixed.is_some()
            && self.words.is_some() == other.words.is_some()
            && self.open.is_empty() == other.open.is_empty()
    }
}

pub(crate) fn nodes_of(parts: &[Part]) -> Nodes {
    let mut all = vec![Node::default()];
    add(&mut all, 0, parts);
    finish(&mut all);
    all
}

/// From the last one to the first, because what is in a part comes after it.
fn finish(all: &mut [Node]) {
    for place in (0..all.len()).rev() {
        let Some(node) = all.get(place) else { continue };
        let mut hasher = DefaultHasher::new();
        let mut start = String::new();
        let own = [&node.open, node.words.as_ref().or(node.fixed.as_ref()).unwrap_or(&node.open)];
        (&own, &node.close, node.fixed.is_some()).hash(&mut hasher);
        start.extend(own.map(|piece| beginning(piece)));
        for child in node.children.iter().filter_map(|child| all.get(*child)) {
            (&child.before, child.hash).hash(&mut hasher);
            if start.len() < LOOKED_AT {
                start.push_str(beginning(&child.before));
                start.push_str(&child.start);
            }
        }
        start.truncate(start.floor_char_boundary(LOOKED_AT));
        if let Some(node) = all.get_mut(place) {
            (node.hash, node.start) = (hasher.finish(), start);
        }
    }
}

fn beginning(text: &str) -> &str {
    text.get(..text.floor_char_boundary(LOOKED_AT)).unwrap_or(text)
}

fn add(all: &mut Nodes, parent: usize, parts: &[Part]) {
    for part in parts {
        let mut node = Node { before: part.before.clone(), parent, ..Node::default() };
        match &part.body {
            Body::Words(words) => node.words = Some(words.clone()),
            Body::Fixed(source) => node.fixed = Some(source.clone()),
            Body::Element { open, close, inside } => {
                (node.open, node.close) = (open.clone(), close.clone());
                if let Inside::Words(words) = inside {
                    node.words = Some(words.clone());
                }
            }
        }
        let place = push(all, node);
        add(all, place, part.body.parts());
    }
}

fn push(all: &mut Nodes, node: Node) -> usize {
    let (place, parent) = (all.len(), node.parent);
    all.push(node);
    if let Some(parent) = all.get_mut(parent) {
        parent.children.push(place);
    }
    place
}

pub(crate) fn nodes_now(tree: &LoroTree) -> Nodes {
    let mut all = vec![Node::default()];
    let mut waiting = vec![(0, TreeParentId::Root)];
    while let Some((parent, id)) = waiting.pop() {
        for id in tree.children(id).unwrap_or_default() {
            let now = now(tree, id);
            let node = Node {
                open: now.start_tag(),
                words: now.words(),
                before: now.before,
                close: now.close,
                fixed: now.fixed,
                parent,
                id: Some(id),
                text: now.text,
                changes: now.changes,
                ..Node::default()
            };
            waiting.push((push(&mut all, node), TreeParentId::Node(id)));
        }
    }
    finish(&mut all);
    all
}

/// For each part of the new one, which one of the old ones it was.
pub(crate) fn matched(old: &[Node], new: &[Node]) -> HashMap<usize, usize> {
    let matching = Matching {
        old,
        new,
        of_old: Counts::of(old),
        of_new: Counts::of(new),
        until: Some(Instant::now() + PATIENCE),
    };
    let mut pairs = HashMap::from([(0, 0)]);
    let mut waiting = vec![(0, 0)];
    loop {
        while let Some((before, after)) = waiting.pop() {
            let (Some(before), Some(after)) = (old.get(before), new.get(after)) else { continue };
            for (one, other) in matching.children(&before.children, &after.children) {
                pairs.insert(other, one);
                waiting.push((one, other));
            }
        }
        // What was moved somewhere else.
        let taken: HashSet<_> = pairs.values().copied().collect();
        let mut left: HashMap<u64, Vec<usize>> = HashMap::new();
        for (place, node) in old.iter().enumerate().skip(1).rev() {
            if !taken.contains(&place) && matching.of_old.all_in(&matching.of_new, node) {
                left.entry(node.hash).or_default().push(place);
            }
        }
        // With everything in them. They are looked at together.
        let mut found_now = HashSet::new();
        for (place, node) in new.iter().enumerate().skip(1) {
            if found_now.contains(&node.parent) {
                found_now.insert(place);
            } else if !pairs.contains_key(&place)
                && let Some(found) = left.get_mut(&node.hash).and_then(Vec::pop)
            {
                pairs.insert(place, found);
                waiting.push((found, place));
                found_now.insert(place);
            }
        }
        if waiting.is_empty() {
            return pairs;
        }
    }
}

/// How many of each there are.
struct Counts(HashMap<u64, usize>);

impl Counts {
    fn of(all: &[Node]) -> Self {
        let mut counts = HashMap::new();
        all.iter().skip(1).for_each(|node| *counts.entry(node.hash).or_default() += 1);
        Self(counts)
    }

    fn count(&self, node: &Node) -> usize {
        self.0.get(&node.hash).copied().unwrap_or(0)
    }

    /// Whether another page has all of them. Then one that isn't in its place was moved, and isn't another one now.
    fn all_in(&self, other: &Self, node: &Node) -> bool {
        let (own, others) = (self.count(node), other.count(node));
        // Several short ones, such as empty cells, say nothing.
        (own == 1 || node.start.len() > 12) && own <= others
    }
}

struct Matching<'a> {
    old: &'a [Node],
    new: &'a [Node],
    of_old: Counts,
    of_new: Counts,
    /// After this, whatever is the same is still found, but in no order.
    until: Option<Instant>,
}

impl Matching<'_> {
    fn children(&self, before: &[usize], after: &[usize]) -> Vec<(usize, usize)> {
        let hashes = |all: &[Node], places: &[usize]| -> Vec<u64> {
            places.iter().filter_map(|place| all.get(*place)).map(|node| node.hash).collect()
        };
        let mut pairs = Vec::new();
        for operation in capture_diff_slices_deadline(
            Algorithm::Patience,
            &hashes(self.old, before),
            &hashes(self.new, after),
            self.until,
        ) {
            let gone = before.get(operation.old_range()).unwrap_or_default();
            let fresh = after.get(operation.new_range()).unwrap_or_default();
            if matches!(operation, DiffOp::Equal { .. }) {
                pairs.extend(gone.iter().copied().zip(fresh.iter().copied()));
            } else {
                pairs.extend(self.changed(gone, fresh));
            }
        }
        pairs.retain(|(one, other)| {
            self.old.get(*one).zip(self.new.get(*other)).is_some_and(|(one, other)| one.is_like(other))
        });
        pairs
    }

    /// Which of these is which, although it is different now.
    fn changed(&self, gone: &[usize], fresh: &[usize]) -> Vec<(usize, usize)> {
        let left = |all: &[Node], places: &[usize], own: &Counts, other: &Counts| -> Vec<usize> {
            let is_left = |place: &usize| all.get(*place).is_some_and(|node| !own.all_in(other, node));
            places.iter().copied().filter(is_left).collect()
        };
        let gone = left(self.old, gone, &self.of_old, &self.of_new);
        let fresh = left(self.new, fresh, &self.of_new, &self.of_old);
        if let ([one], [other]) = (&*gone, &*fresh) {
            return vec![(*one, *other)];
        }
        let starts = |all: &'_ [Node], places: &[usize]| -> Vec<String> {
            places.iter().filter_map(|place| all.get(*place)).map(|node| node.start.clone()).collect()
        };
        let (old, new) = (starts(self.old, &gone), starts(self.new, &fresh));
        let old: Vec<_> = old.iter().map(String::as_str).collect();
        let new: Vec<_> = new.iter().map(String::as_str).collect();
        let pairs = alike(&old, &new).into_iter();
        pairs.filter_map(|(one, other)| Some((*gone.get(one)?, *fresh.get(other)?))).collect()
    }
}
