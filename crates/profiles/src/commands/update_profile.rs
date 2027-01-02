use huxflux_kernel::{ProfileId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    commands::create_profile::save, profiles_events::ProfileEvent, profiles_model::ProfileContent,
    profiles_queries,
};

/// Applies to everyone who has it, from their next turn on.
pub fn update_profile(tx: &mut Tx<'_>, caller: Caller, id: ProfileId, content: ProfileContent) -> Result<()> {
    if profiles_queries::content(tx.connection(), Some(id))? == content {
        return Ok(());
    }
    save(tx, caller, id, content, |id, content| ProfileEvent::ProfileChanged { id, content })
}
