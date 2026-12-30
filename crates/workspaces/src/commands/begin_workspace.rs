use huxflux_kernel::{Result, WorkspaceId};
use huxflux_machines::send_command;
use huxflux_protocol::{PREPARE_WORKSPACE, PrepareWorkspace};
use huxflux_store::Tx;

use crate::{
    commands::create_workspace::source,
    workspaces_earlier_store,
    workspaces_model::{Workspace, WorkspaceState},
    workspaces_reactions::save_and_publish,
    workspaces_store,
};

/// Prepares a planned workspace, because its agent has something to do. Does nothing in any other state. If it fails,
/// nothing has changed, so it can be tried again.
pub fn begin_workspace(tx: &mut Tx<'_>, id: WorkspaceId) -> Result<()> {
    let known = workspaces_store::workspace(tx.connection(), id)?;
    let Some(planned) = known.filter(|known| known.state == WorkspaceState::Planned) else { return Ok(()) };
    let prepare = PrepareWorkspace {
        workspace: id,
        repository: planned.repository.map(|id| source(tx, planned.machine, id)).transpose()?,
        line: planned.line.clone(),
        base: planned.base.clone(),
        from: workspaces_earlier_store::from(tx.connection(), id)?,
        direct: false,
        copy: None,
    };
    let command = send_command(tx, planned.machine, PREPARE_WORKSPACE, serde_json::to_value(prepare)?)?;
    save_and_publish(tx, &Workspace { state: WorkspaceState::Preparing, ..planned }, Some(command))
}
