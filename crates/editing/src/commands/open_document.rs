use huxflux_artifacts::to_edit;
use huxflux_documents::Document;
use huxflux_files::Files;
use huxflux_kernel::{ArtifactId, Result};
use huxflux_store::Tx;

use crate::{
    editing_model::kind_of,
    editing_open::{Open, begin},
    editing_store as store,
};

/// Goes on with the saved document, or begins a new one. It can still miss a newer version of the artifact.
pub(crate) fn open_document(tx: &mut Tx<'_>, files: &Files, artifact: ArtifactId) -> Result<Open> {
    let (found, _) = to_edit(tx, artifact)?;
    let kind = kind_of(&found.kind)?;
    let Some(saved) = store::saved(tx.connection(), artifact)? else { return begin(tx, files, artifact) };
    let (content, changes) = store::content(tx.connection(), artifact)?;
    let own = store::next_editor(tx.connection(), artifact)?;
    let document = Document::open(kind, &content, &changes, own)?;
    let unsaved = changes.iter().map(Vec::len).sum();
    Ok(Open { artifact, id: saved.id, version: saved.version, document, unsaved })
}
