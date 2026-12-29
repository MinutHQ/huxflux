use huxflux_kernel::{CommandId, MachineId, Result};
use huxflux_protocol::{COMMAND_DONE, COMMAND_FAILED, RunnerEvent, WorkspacePrepared};
use huxflux_store::{NewEvent, Tx};

use crate::{
    workspaces_model::{Reply, Workspace, WorkspaceState, after_reply},
    workspaces_store,
};

/// Handles the runner's reply if it is about a workspace, and returns that workspace as it is now.
pub fn react(tx: &mut Tx<'_>, machine: MachineId, event: &RunnerEvent) -> Result<Option<Workspace>> {
    let (Some(command), COMMAND_DONE | COMMAND_FAILED) = (event.command, event.kind.as_str()) else {
        return Ok(None);
    };
    let Some(workspace) = workspaces_store::waiting_for(tx.connection(), machine, command)? else {
        return Ok(None);
    };
    let reply = if event.kind == COMMAND_FAILED {
        Reply::Failed(event.content()?)
    } else if workspace.state == WorkspaceState::Preparing {
        let WorkspacePrepared { folder, line } = event.content()?;
        Reply::Prepared { folder, line }
    } else {
        Reply::Removed
    };
    let workspace = after_reply(&workspace, reply)?;
    save_and_publish(tx, &workspace, None)?;
    Ok(Some(workspace))
}

pub(crate) fn save_and_publish(
    tx: &mut Tx<'_>,
    workspace: &Workspace,
    command: Option<CommandId>,
) -> Result<()> {
    workspaces_store::save(tx.connection(), workspace, command)?;
    tx.publish(NewEvent {
        topic: format!("workspace:{}", workspace.id),
        kind: workspace.state.event(),
        actor: None,
        data: serde_json::to_value(workspace)?,
    })
}
