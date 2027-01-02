use huxflux_kernel::Result;
use huxflux_store::Tx;

use crate::files_store;

/// Files that nothing else uses are removed a day later.
pub fn stop_using(tx: &mut Tx<'_>, used_by: &str) -> Result<()> {
    files_store::remove_uses(tx.connection(), used_by, tx.now().as_millisecond())
}
