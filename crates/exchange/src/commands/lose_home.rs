use huxflux_artifacts::drop_copy;
use huxflux_kernel::Result;
use huxflux_store::Tx;

use crate::{exchange_model::Link, exchange_store as store};

/// The user has no access there anymore, or it was deleted. What was made here stays.
pub(crate) fn lose_home(tx: &mut Tx<'_>, link: &Link) -> Result<()> {
    if store::link(tx.connection(), link.artifact)?.as_ref() != Some(link) {
        return Ok(());
    }
    store::remove_link(tx.connection(), link.artifact)?;
    match drop_copy(tx, link.artifact) {
        Err(error) if error.code() == "artifact_not_found" => Ok(()),
        dropped => dropped.map(drop),
    }
}
