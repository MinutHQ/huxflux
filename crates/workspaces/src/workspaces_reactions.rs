use huxflux_kernel::{CommandId, Error, MachineId, Result};
use huxflux_protocol::{
    COMMAND_DONE, COMMAND_FAILED, RunnerEvent, WORKSPACE_LINE, WorkspaceLine, WorkspacePrepared,
};
use huxflux_store::{NewEvent, Tx};

use crate::{
    workspaces_model::{Reply, Workspace, WorkspaceState, after_reply},
    workspaces_store,
};

/// Handles what the runner says about workspaces. Returns the workspace if its state changed.
pub fn react(tx: &mut Tx<'_>, machine: MachineId, event: &RunnerEvent) -> Result<Option<Workspace>> {
    if event.kind == WORKSPACE_LINE {
        return line_reported(tx, machine, event.content()?).map(|()| None);
    }
    let (Some(command), COMMAND_DONE | COMMAND_FAILED) = (event.command, event.kind.as_str()) else {
        return Ok(None);
    };
    let Some(workspace) = workspaces_store::waiting_for(tx.connection(), machine, command)? else {
        return Ok(None);
    };
    let reply = if event.kind == COMMAND_FAILED {
        Reply::Failed(event.content()?)
    } else if workspace.state == WorkspaceState::Preparing {
        let WorkspacePrepared { folder } = event.content()?;
        Reply::Prepared { folder }
    } else {
        Reply::Removed
    };
    let workspace = after_reply(&workspace, reply)?;
    save_and_publish(tx, &workspace, None)?;
    Ok(Some(workspace))
}

fn line_reported(tx: &mut Tx<'_>, machine: MachineId, reported: WorkspaceLine) -> Result<()> {
    let WorkspaceLine { workspace, line, operation } = reported;
    let known = workspaces_store::workspace(tx.connection(), workspace)?
        .filter(|known| known.machine == machine)
        .ok_or_else(|| Error::not_found("workspace_not_found", "This machine has no such workspace."))?;
    if (&known.line, &known.operation) == (&line, &operation) {
        return Ok(());
    }
    let workspace = Workspace { line, operation, ..known };
    workspaces_store::save_line(tx.connection(), &workspace)?;
    publish(tx, &workspace, "workspace.line_changed")
}

pub(crate) fn save_and_publish(
    tx: &mut Tx<'_>,
    workspace: &Workspace,
    command: Option<CommandId>,
) -> Result<()> {
    workspaces_store::save(tx.connection(), workspace, command)?;
    publish(tx, workspace, workspace.state.event())
}

fn publish(tx: &mut Tx<'_>, workspace: &Workspace, kind: &'static str) -> Result<()> {
    tx.publish(NewEvent {
        topic: format!("workspace:{}", workspace.id),
        kind,
        actor: None,
        data: serde_json::to_value(workspace)?,
    })
}
