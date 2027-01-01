use huxflux_access::remove_link;
use huxflux_kernel::{LinkId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::links_store;

/// Ends both directions at once: the keys of all its bots, and what this hub has for the other system. `caller` is
/// missing if that system ended it.
pub fn end_link(tx: &mut Tx<'_>, caller: Option<Caller>, link: LinkId) -> Result<()> {
    remove_link(tx, caller, link)?;
    links_store::remove_system(tx.connection(), link)
}
