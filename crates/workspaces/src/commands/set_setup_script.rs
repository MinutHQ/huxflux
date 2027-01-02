use huxflux_kernel::{RepositoryId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    workspaces_events::WorkspaceEvent,
    workspaces_queries,
    workspaces_setup::{SetupScript, checked},
    workspaces_setup_store,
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
    workspaces_queries::repository(tx.connection(), repository)?;
    workspaces_setup_store::save_script(tx.connection(), repository, script.as_ref())?;
    tx.publish(NewEvent::new(
        format!("repository:{repository}"),
        Some(caller.name()),
        &WorkspaceEvent::SetupScriptChanged(script),
    )?)
}
