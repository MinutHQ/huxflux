use huxflux_kernel::{Error, Result, SandboxId};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    sandboxes_events::SandboxEvent,
    sandboxes_model::{Fate, Unknown},
    sandboxes_unknown::save_unknown,
    sandboxes_unknown_store,
};

/// Leaves one that this hub doesn't know alone, such as one of another hub with the same key. The user isn't asked again.
pub fn keep_unknown(tx: &mut Tx<'_>, caller: Caller, id: SandboxId) -> Result<()> {
    caller.require_user()?;
    if decide(tx, id, Fate::Kept)? {
        return Ok(());
    }
    Err(Error::not_found("sandbox_not_found", "There is no unknown sandbox with this ID."))
}

/// Returns false if there is none that is unknown.
pub(crate) fn decide(tx: &mut Tx<'_>, id: SandboxId, fate: Fate) -> Result<bool> {
    let Some(one) = sandboxes_unknown_store::find(tx.connection(), id)? else { return Ok(false) };
    if one.fate != Fate::Deleted {
        let happened = if fate == Fate::Deleted { SandboxEvent::Unwanted } else { SandboxEvent::Unknown };
        save_unknown(tx, happened, &Unknown { fate, ..one })?;
    }
    Ok(true)
}
