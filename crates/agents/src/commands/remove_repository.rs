use huxflux_kernel::{RepositoryId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;
use huxflux_workspaces::{hide_repository, workspaces};

use crate::{agents_archive_flow::put_away_with_repository, agents_store};

/// Archives every chat in it and takes it from the list. Nothing on any machine is deleted.
pub fn remove_repository(tx: &mut Tx<'_>, caller: Caller, id: RepositoryId) -> Result<()> {
    hide_repository(tx, caller, id)?;
    for place in workspaces(tx.connection())?.into_iter().filter(|place| place.repository == Some(id)) {
        if let Some(agent) = agents_store::agent_in(tx.connection(), place.id)? {
            put_away_with_repository(tx, caller, &agent)?;
        }
    }
    Ok(())
}
