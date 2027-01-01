//! What an editor of pages does, without its screen.

use huxflux_documents::{Document, Kind};
use loro::{LoroText, LoroTree, TreeID, TreeParentId};

use crate::support::{Editor, HUB};

pub(crate) fn page(source: &str) -> Document {
    Document::new(Kind::Html, source, HUB).unwrap()
}

impl Editor {
    pub(crate) fn tree(&self) -> LoroTree {
        let tree = self.doc.get_tree("page");
        tree.enable_fractional_index(0);
        tree
    }

    /// All parts, from the top of the page to its end.
    pub(crate) fn parts(&self) -> Vec<TreeID> {
        let (tree, mut all) = (self.tree(), Vec::new());
        let mut waiting = tree.children(TreeParentId::Root).unwrap_or_default();
        waiting.reverse();
        while let Some(id) = waiting.pop() {
            all.push(id);
            waiting.extend(tree.children(id).unwrap_or_default().into_iter().rev());
        }
        all
    }

    pub(crate) fn words(&self, part: TreeID) -> Option<LoroText> {
        let about = self.tree().get_meta(part).unwrap();
        about.get("t")?.into_container().ok()?.into_text().ok()
    }

    fn says(&self, part: TreeID, key: &str) -> Option<String> {
        let value = self.tree().get_meta(part).unwrap().get(key)?.into_value().ok()?;
        Some(value.into_string().ok()?.to_string())
    }

    /// The part with these words in it, or with this in its tag.
    pub(crate) fn part(&self, words: &str) -> TreeID {
        let has = |part: &TreeID| {
            self.words(*part).is_some_and(|text| text.to_string().contains(words))
                || self.says(*part, "o").is_some_and(|open| open.contains(words))
        };
        self.parts().into_iter().find(has).unwrap()
    }

    /// Writes this right after other words.
    pub(crate) fn writes(&self, after: &str, new: &str) {
        let text = self.words(self.part(after)).unwrap();
        let whole = text.to_string();
        let at = whole.get(..whole.find(after).unwrap() + after.len()).unwrap().chars().count();
        text.insert(at, new).unwrap();
        self.doc.commit();
    }

    pub(crate) fn sets(&self, part: TreeID, key: &str, value: Option<&str>) {
        let about = self.tree().get_meta(part).unwrap();
        match value {
            Some(value) => about.insert(key, value).unwrap(),
            None => about.insert(key, false).unwrap(),
        }
        self.doc.commit();
    }

    pub(crate) fn removes(&self, part: TreeID) {
        self.tree().delete(part).unwrap();
        self.doc.commit();
    }

    pub(crate) fn moves_after(&self, part: TreeID, other: TreeID) {
        self.tree().mov_after(part, other).unwrap();
        self.doc.commit();
    }

    pub(crate) fn adds(&self, parent: impl Into<TreeParentId>, at: usize, tag: &str, words: &str) -> TreeID {
        let tree = self.tree();
        let id = tree.create_at(parent, at).unwrap();
        let about = tree.get_meta(id).unwrap();
        about.insert("o", format!("<{tag}>")).unwrap();
        about.insert("c", format!("</{tag}>")).unwrap();
        about.insert_container("t", LoroText::new()).unwrap().insert(0, words).unwrap();
        self.doc.commit();
        id
    }

    pub(crate) fn changes_a_page(&self, random: &mut fastrand::Rng) {
        for _ in 0..random.usize(1..4) {
            let (parts, tree) = (self.parts(), self.tree());
            let Some(one) = random.choice(&parts).copied() else {
                self.adds(None, 0, "p", "first");
                continue;
            };
            let other = *random.choice(&parts).unwrap();
            match random.u8(..12) {
                0..5 => {
                    let Some(text) = self.words(one) else { continue };
                    let length = text.len_unicode();
                    if length > 0 && random.bool() {
                        let at = random.usize(..length);
                        text.delete(at, random.usize(1..=(length - at).min(4))).unwrap();
                    }
                    let new = ["a", "ö 🥾", "<b>", "</b>", "&amp;", "<br>", "</p>"][random.usize(..7)];
                    text.insert(random.usize(..=text.len_unicode()), new).unwrap();
                }
                5 => drop(tree.mov_after(one, other)),
                6 => drop(tree.mov(one, other)),
                7 => drop(tree.mov_to(one, TreeParentId::Root, 0)),
                8 => tree.delete(one).unwrap(),
                9 => drop(self.adds(other, 0, "div", "new")),
                10 => self.sets(one, "s:color", random.bool().then_some("red")),
                _ => self.sets(one, "a:title", Some("\"&<")),
            }
            if random.bool() {
                self.doc.commit();
            }
        }
        self.doc.commit();
    }
}
