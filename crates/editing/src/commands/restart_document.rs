use huxflux_files::Files;
use huxflux_kernel::Result;
use huxflux_store::Tx;

use crate::{
    commands::save_document::{Settled, save_document},
    editing_open::{Open, begin, deleted},
    editing_store as store,
};

/// A document remembers every step, and so also what the user deleted from the artifact. After that it begins again,
/// with what is in it now.
pub(crate) fn restart_document(tx: &mut Tx<'_>, files: &Files, open: &mut Open) -> Result<Settled> {
    let now = deleted(tx, open.artifact)?;
    if store::saved(tx.connection(), open.artifact)?.is_some_and(|saved| saved.deleted == now) {
        return Ok(Settled::default());
    }
    let settled = save_document(tx, files, open)?;
    *open = begin(tx, files, open.artifact)?;
    Ok(Settled { is_new: true, ..settled })
}
