use huxflux_kernel::{MachineId, RepositoryId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    workspaces_events::WorkspaceEvent, workspaces_model::check_folder, workspaces_queries,
    workspaces_repositories_store,
};

/// The machine already has a copy here, so it doesn't have to download one.
pub fn set_repository_folder(
    tx: &mut Tx<'_>,
    caller: Caller,
    repository: RepositoryId,
    machine: MachineId,
    folder: &str,
) -> Result<()> {
    caller.require_user()?;
    let folder = check_folder(folder)?;
    workspaces_queries::repository(tx.connection(), repository)?;
    workspaces_repositories_store::save_folder(tx.connection(), repository, machine, folder)?;
    tx.publish(NewEvent::new(
        format!("repository:{repository}"),
        Some(caller.name()),
        &WorkspaceEvent::RepositoryFolderSet { machine, folder: folder.into() },
    )?)
}
