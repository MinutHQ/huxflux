use huxflux_kernel::{Error, MachineId, RepositoryId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{workspaces_model::check_folder, workspaces_store};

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
    if workspaces_store::repository_by_id(tx.connection(), repository)?.is_none() {
        return Err(Error::not_found("repository_not_found", "There is no such repository."));
    }
    workspaces_store::save_folder(tx.connection(), repository, machine, folder)?;
    tx.publish(NewEvent {
        topic: format!("repository:{repository}"),
        kind: "repository.folder_set",
        actor: Some(caller.name()),
        data: serde_json::json!({ "machine": machine, "folder": folder }),
    })
}
