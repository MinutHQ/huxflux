use huxflux_kernel::{RepositoryId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    workspaces_events::WorkspaceEvent, workspaces_queries, workspaces_repositories_store,
    workspaces_setup::checked_script,
};

/// What starts the program in a workspace, such as a development server. An empty one removes it.
pub fn set_run_script(tx: &mut Tx<'_>, caller: Caller, repository: RepositoryId, script: &str) -> Result<()> {
    caller.require_user()?;
    let script = checked_script(script)?;
    workspaces_queries::repository(tx.connection(), repository)?;
    workspaces_repositories_store::save_run_script(tx.connection(), repository, script)?;
    tx.publish(NewEvent::new(
        format!("repository:{repository}"),
        Some(caller.name()),
        &WorkspaceEvent::RunScriptChanged(script.map(Into::into)),
    )?)
}
