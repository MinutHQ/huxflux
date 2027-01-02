use std::panic::{AssertUnwindSafe, catch_unwind};

use huxflux_kernel::{Error, Result};
use loro::{ExportMode, LoroDoc, LoroText, VersionVector};

use crate::{
    checking::{check, counted},
    difference::{edits, merged as merged_text},
    page_document, page_merge, place,
};

/// The most that can be changed together, in bytes. What is larger can still be changed as a file.
pub const LARGEST: usize = 2 * 1024 * 1024;
/// Where a document has its text. Editors use the same name.
pub(crate) const TEXT: &str = "text";
/// What everyone did is kept as long as people may still come back with changes. This limits it.
const LARGEST_HISTORY: usize = 32 * 1024 * 1024;

/// One editor that is open. Whoever keeps the document gives each a new one.
pub type Peer = u64;

/// What a document consists of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// One text, which is Markdown.
    Markdown,
    /// A page, as a tree of sections, paragraphs and pictures.
    Html,
}

/// A change that is now in the document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Received {
    /// For everybody else, in Loro's format. Empty if everything was known already.
    pub passed_on: Vec<u8>,
}

/// What several people change at the same time, with what each of them did.
pub struct Document {
    doc: LoroDoc,
    kind: Kind,
    /// It can't be trusted any more, because something in Loro failed in the middle.
    is_harmed: bool,
}

impl Document {
    /// Starts with a file. `own` is for what is merged into it here.
    pub fn new(kind: Kind, source: &str, own: Peer) -> Result<Self> {
        check_size(source)?;
        let document = Self { doc: LoroDoc::new(), kind, is_harmed: false };
        document.guarded(|doc| {
            doc.set_peer_id(own)?;
            match kind {
                Kind::Markdown => doc.get_text(TEXT).insert(0, source)?,
                Kind::Html => page_document::fill(doc, source)?,
            }
            doc.commit();
            Ok(())
        })?;
        Ok(document)
    }

    /// As it was saved, with the changes since then. `own` must be another one than before.
    pub fn open(kind: Kind, saved: &[u8], changes: &[Vec<u8>], own: Peer) -> Result<Self> {
        let document = Self { doc: LoroDoc::new(), kind, is_harmed: false };
        document.guarded(|doc| {
            doc.import(saved)?;
            for change in changes {
                doc.import(change)?;
            }
            doc.set_peer_id(own)?;
            Ok(())
        })?;
        Ok(document)
    }

    /// Everything in Loro that can fail goes through here, because a panic in it must only end this document.
    fn guarded<T>(&self, work: impl FnOnce(&LoroDoc) -> Result<T>) -> Result<T> {
        if self.is_harmed {
            return Err(harmed());
        }
        catch_unwind(AssertUnwindSafe(|| work(&self.doc))).unwrap_or_else(|_| Err(harmed()))
    }

    /// Open it again from what was saved.
    pub fn is_harmed(&self) -> bool {
        self.is_harmed
    }

    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// Takes what somebody sent, as Loro's JSON. They can only have done it as `peer`.
    pub fn receive(&mut self, json: &str, peer: Peer) -> Result<Received> {
        let (sent, end) = self.guarded(|doc| check(doc, self.kind, json, peer))?;
        let before = self.doc.oplog_vv();
        if counted(&before, peer) >= end {
            return Ok(Received { passed_on: Vec::new() });
        }
        let done = self.guarded(|doc| {
            let status = doc.import_json_updates(sent)?;
            let has_all = counted(&doc.oplog_vv(), peer) == end && counted(&doc.state_vv(), peer) == end;
            if status.pending.is_some() || !has_all {
                return Err(harmed());
            }
            Ok(doc.export(ExportMode::updates(&before))?)
        });
        let passed_on = done.map_err(|_| {
            self.is_harmed = true;
            crate::checking::broken("it doesn't fit the document")
        })?;
        Ok(Received { passed_on })
    }

    /// Of its content, in bytes. Ask after `receive`, because that doesn't check it against `LARGEST`.
    pub fn size(&self) -> usize {
        match self.kind {
            Kind::Markdown => self.doc.get_text(TEXT).len_utf8(),
            Kind::Html => self.written().map_or(0, |written| written.len()),
        }
    }

    /// Adds what is different between two versions of the file, whatever people did since the first one.
    /// Returns what everybody else has to get.
    pub fn merge(&mut self, base: &str, new: &str) -> Result<Vec<u8>> {
        check_size(new)?;
        if base == new {
            return Ok(Vec::new());
        }
        let now = self.written()?;
        let before = self.doc.oplog_vv();
        if self.kind == Kind::Html {
            let done = self.guarded(|doc| {
                page_merge::merge(doc, base, new)?;
                doc.commit();
                Ok(doc.export(ExportMode::updates(&before))?)
            });
            self.is_harmed |= done.is_err();
            return done;
        }
        let edits = edits(base, &now, new);
        if edits.is_empty() {
            return Ok(Vec::new());
        }
        let done = self.guarded(|doc| {
            let text = doc.get_text(TEXT);
            for edit in &edits {
                change(&text, edit.at.start, edit.at.len(), &edit.text)?;
            }
            doc.commit();
            Ok(doc.export(ExportMode::updates(&before))?)
        });
        self.is_harmed |= done.is_err();
        done
    }

    /// The content of the file.
    pub fn written(&self) -> Result<String> {
        self.guarded(|doc| {
            Ok(match self.kind {
                Kind::Markdown => doc.get_text(TEXT).to_string(),
                Kind::Html => page_document::written(doc),
            })
        })
    }

    /// For somebody who has nothing yet, and to save it.
    pub fn everything(&self) -> Result<Vec<u8>> {
        self.guarded(|doc| Ok(doc.export(ExportMode::Snapshot)?))
    }

    /// The same, after making sure that it opens as the same document again. `None` if it doesn't, or if there is too
    /// much history in it. Then start a new one from the file.
    pub fn to_keep(&self) -> Result<Option<Vec<u8>>> {
        let (saved, now) = (self.everything()?, self.written()?);
        let again = Self::open(self.kind, &saved, &[], 1).and_then(|again| again.written());
        Ok((saved.len() <= LARGEST_HISTORY && again.is_ok_and(|again| again == now)).then_some(saved))
    }

    /// What somebody misses who has this version of it.
    pub fn since(&self, version: &[u8]) -> Result<Vec<u8>> {
        let unknown = || Error::invalid("unknown_version", "This isn't a version of the document.");
        if version.len() > 64 * 1024 {
            return Err(unknown());
        }
        self.guarded(|doc| {
            let version = VersionVector::decode(version).map_err(|_| unknown())?;
            Ok(doc.export(ExportMode::updates(&version))?)
        })
        .map_err(|_| unknown())
    }

    /// Where the newest change since this version is, as editors say it about their own cursor. It shows people where
    /// an agent works that has no editor. `None` if nothing is left there.
    pub fn place_since(&self, version: &[u8]) -> Result<Option<String>> {
        self.guarded(|doc| {
            let version = VersionVector::decode(version)?;
            place::changed(doc, self.kind, &doc.try_vv_to_frontiers(&version)?)
        })
    }

    /// What it includes, in Loro's format.
    pub fn version(&self) -> Vec<u8> {
        self.doc.oplog_vv().encode()
    }
}

/// `ours` with what changed from `base` to `theirs`. `None` if they can't be put together.
pub fn merged(kind: Kind, base: &str, ours: &str, theirs: &str) -> Option<String> {
    if kind == Kind::Markdown {
        return Some(merged_text(base, ours, theirs));
    }
    let mut document = Document::new(kind, ours, 1).ok()?;
    document.merge(base, theirs).ok()?;
    document.written().ok()
}

fn change(text: &LoroText, at: usize, delete: usize, insert: &str) -> Result<()> {
    if delete > 0 {
        text.delete(at, delete)?;
    }
    if !insert.is_empty() {
        text.insert(at, insert)?;
    }
    Ok(())
}

fn check_size(source: &str) -> Result<()> {
    if source.len() > LARGEST {
        let text = format!("Only files of up to {} MB can be edited together.", LARGEST >> 20);
        return Err(Error::invalid("too_large_to_edit", text));
    }
    if source.contains('\0') {
        return Err(Error::invalid("not_text", "This file isn't text."));
    }
    Ok(())
}

fn harmed() -> Error {
    Error::internal(std::io::Error::other("a document can't be used any more"))
}
