use huxflux_artifacts::{artifact, text_of, to_edit};
use huxflux_documents::{Document, LARGEST};
use huxflux_files::Files;
use huxflux_kernel::{ArtifactId, DocumentId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    editing_model::kind_of,
    editing_store::{self as store, Saved},
};

/// A document that is in memory. The database always has the same.
pub(crate) struct Open {
    pub(crate) artifact: ArtifactId,
    pub(crate) id: DocumentId,
    /// The version of the artifact that is in it.
    pub(crate) version: u32,
    pub(crate) document: Document,
    /// Of single changes that aren't in a version yet, in bytes.
    pub(crate) unsaved: usize,
}

impl Open {
    /// Another one after every change.
    pub(crate) fn mark(&self) -> (DocumentId, u32, usize, Vec<u8>) {
        (self.id, self.version, self.unsaved, self.document.version())
    }

    /// Keeps what was done to it, for everybody who comes later.
    pub(crate) fn keep_change(&mut self, tx: &Tx<'_>, change: &[u8]) -> Result<()> {
        store::add_change(tx.connection(), self.artifact, change)?;
        self.unsaved += change.len();
        Ok(())
    }
}

/// How many versions of the artifact have been deleted.
pub(crate) fn deleted(tx: &Tx<'_>, id: ArtifactId) -> Result<u32> {
    let versions = artifact(tx.connection(), Caller::User, id)?.versions;
    Ok(u32::try_from(versions.iter().filter(|version| version.deleted).count())?)
}

/// Begins with the newest version. Everybody who had another document has to open this one.
pub(crate) fn begin(tx: &Tx<'_>, files: &Files, artifact: ArtifactId) -> Result<Open> {
    let (found, manifest) = to_edit(tx, artifact)?;
    let kind = kind_of(&found.kind)?;
    let source = text_of(files, &manifest, LARGEST)?;
    let document = Document::new(kind, &source, 0)?;
    let saved = Saved {
        artifact,
        id: DocumentId::generate(),
        version: found.version,
        deleted: deleted(tx, artifact)?,
        changed_since_ms: None,
        changed_at_ms: None,
        used_at_ms: tx.now().as_millisecond(),
    };
    store::add(tx.connection(), &saved, &document.everything()?)?;
    Ok(Open { artifact, id: saved.id, version: saved.version, document, unsaved: 0 })
}
