use huxflux_kernel::{MachineId, RepositoryId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;
use huxflux_workspaces::{add_repository_in, workspaces};

use crate::{
    agents_archive_flow::bring_back, agents_archive_store::went_with_repository, agents_flow::go_on,
    agents_store,
};

/// One that was removed comes back with the chats that were archived with it. Those that the user had put away before
/// stay there.
pub fn add_repository(
    tx: &mut Tx<'_>,
    caller: Caller,
    name: &str,
    url: Option<&str>,
    folder: Option<(MachineId, &str)>,
) -> Result<RepositoryId> {
    let id = add_repository_in(tx, caller, name, url, folder)?;
    for place in workspaces(tx.connection())?.into_iter().filter(|place| place.repository == Some(id)) {
        let Some(agent) = agents_store::agent_in(tx.connection(), place.id)? else { continue };
        if went_with_repository(tx.connection(), agent.id)? {
            bring_back(tx, caller, agent.id)?;
            go_on(tx, agent.id)?;
        }
    }
    Ok(id)
}
