use huxflux_artifacts::{Edited, save_edited};
use huxflux_files::Files;
use huxflux_kernel::Result;
use huxflux_store::Tx;

use crate::{
    commands::merge_version::merge_version,
    editing_open::{Open, begin},
    editing_store as store,
};

/// What everybody has to hear after a document was saved.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Settled {
    /// From a version that somebody published meanwhile.
    pub(crate) changes: Vec<u8>,
    /// The artifact has everything now, in this version.
    pub(crate) version: Option<u32>,
    /// It is another document now.
    pub(crate) is_new: bool,
}

/// Makes what people edited the next version of the artifact, in the name of everyone who took part. After that, the
/// single steps are forgotten.
pub(crate) fn save_document(tx: &mut Tx<'_>, files: &Files, open: &mut Open) -> Result<Settled> {
    let changes = merge_version(tx, files, open)?;
    let saved = store::saved(tx.connection(), open.artifact)?;
    if saved.is_none_or(|saved| saved.changed_at_ms.is_none()) {
        return Ok(Settled { changes, ..Settled::default() });
    }
    let by = store::authors(tx.connection(), open.artifact)?;
    let content = open.document.written()?;
    let edited = Edited { artifact: open.artifact, base: open.version, content, by };
    let version = save_edited(tx, files, edited)?.version;
    store::set_version(tx.connection(), open.artifact, version)?;
    open.version = version;
    let kept = open.document.to_keep()?;
    if let Some(content) = &kept {
        store::settle(tx.connection(), open.artifact, content)?;
        open.unsaved = 0;
    } else {
        *open = begin(tx, files, open.artifact)?;
    }
    Ok(Settled { changes, version: Some(version), is_new: kept.is_none() })
}
