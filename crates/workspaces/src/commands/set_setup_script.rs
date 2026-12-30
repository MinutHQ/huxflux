use huxflux_kernel::{Error, RepositoryId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    workspaces_setup::{SetupScript, checked},
    workspaces_setup_store, workspaces_store,
};

/// For workspaces that are made from now on. An empty script removes it.
pub fn set_setup_script(
    tx: &mut Tx<'_>,
    caller: Caller,
    repository: RepositoryId,
    script: SetupScript,
) -> Result<()> {
    caller.require_user()?;
    let script = checked(script)?;
    if workspaces_store::repository_by_id(tx.connection(), repository)?.is_none() {
        return Err(Error::not_found("repository_not_found", "There is no such repository."));
    }
    workspaces_setup_store::save_script(tx.connection(), repository, script.as_ref())?;
    tx.publish(NewEvent {
        topic: format!("repository:{repository}"),
        kind: "repository.setup_script_changed",
        actor: Some(caller.name()),
        data: serde_json::to_value(script)?,
    })
}
