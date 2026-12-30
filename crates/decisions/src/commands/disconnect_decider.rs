use huxflux_kernel::Result;
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{decisions_asking::publish, decisions_store};

/// Also forgets its key.
pub fn disconnect_decider(tx: &mut Tx<'_>, caller: Caller) -> Result<()> {
    caller.require_user()?;
    decisions_store::remove(tx.connection())?;
    publish(tx, Some(caller), None)
}
