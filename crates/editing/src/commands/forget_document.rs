use huxflux_kernel::{ArtifactId, Result};
use huxflux_store::Tx;

use crate::{editing_limits::is_forgotten, editing_store as store};

/// Forgets every step, if nobody can come back with changes any more, or if the artifact is gone.
pub(crate) fn forget_document(tx: &mut Tx<'_>, artifact: ArtifactId, is_gone: bool) -> Result<()> {
    let now_ms = tx.now().as_millisecond();
    let saved = store::saved(tx.connection(), artifact)?;
    if is_gone || saved.is_some_and(|saved| is_forgotten(&saved, now_ms)) {
        store::remove(tx.connection(), artifact)?;
    }
    Ok(())
}
