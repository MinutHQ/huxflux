use huxflux_artifacts::{manifest, text_of, to_edit};
use huxflux_documents::LARGEST;
use huxflux_files::Files;
use huxflux_kernel::Result;
use huxflux_store::Tx;

use crate::{editing_open::Open, editing_store as store};

/// Puts the newest version of the artifact into what people are editing, such as one that an agent has just
/// published. Returns what everybody gets. Empty if nothing is new.
pub(crate) fn merge_version(tx: &mut Tx<'_>, files: &Files, open: &mut Open) -> Result<Vec<u8>> {
    let (found, new) = to_edit(tx, open.artifact)?;
    if found.version == open.version {
        return Ok(Vec::new());
    }
    let new = text_of(files, &new, LARGEST)?;
    let base = match manifest(tx.connection(), open.artifact, open.version) {
        Ok((base, _)) => text_of(files, &base, LARGEST)?,
        // It was deleted right after. What is new in the document can't be told any more, and the artifact is right.
        Err(error) if error.code() == "version_not_found" => open.document.written()?,
        Err(error) => return Err(error),
    };
    let change = open.document.merge(&base, &new)?;
    if !change.is_empty() {
        open.keep_change(tx, &change)?;
    }
    store::set_version(tx.connection(), open.artifact, found.version)?;
    open.version = found.version;
    Ok(change)
}
