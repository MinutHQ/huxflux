use huxflux_kernel::{AgentId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::agents_reading_flow::{publish_reading, read_up_to};

/// The user has seen everything up to the event with this number. What came later stays new. Doing it again or in
/// another order changes nothing.
pub fn mark_read(tx: &mut Tx<'_>, caller: Caller, id: AgentId, to: u64) -> Result<()> {
    caller.require_user()?;
    if read_up_to(tx, id, to)? { publish_reading(tx, id, caller) } else { Ok(()) }
}
