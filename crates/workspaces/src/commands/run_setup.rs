use huxflux_kernel::{Error, Result, TerminalId, WorkspaceId};
use huxflux_machines::send_command;
use huxflux_protocol::{Limits, RUN_SETUP, RunSetup};
use huxflux_store::Tx;

use crate::{
    workspaces_model::{Workspace, WorkspaceState},
    workspaces_setup::{Setup, SetupState, publish},
    workspaces_setup_store::{self, script},
    workspaces_store,
};

/// For a workspace that has just become ready. Does nothing if there is no script, or if it ran before.
pub fn begin_setup(tx: &mut Tx<'_>, workspace: &Workspace, limits: Limits) -> Result<()> {
    let is_known = workspaces_setup_store::setup(tx.connection(), workspace.id)?.is_some();
    // The user's own folder is already as they want it.
    if is_known || workspace.used_folder.is_some() || workspace.state != WorkspaceState::Ready {
        return Ok(());
    }
    start(tx, workspace, limits).map(drop)
}

/// Runs the script again as it is now. Whoever calls it must have checked that this is the user.
pub fn run_setup(tx: &mut Tx<'_>, id: WorkspaceId, limits: Limits) -> Result<()> {
    let workspace = workspaces_store::workspace(tx.connection(), id)?
        .ok_or_else(|| Error::not_found("workspace_not_found", "There is no such workspace."))?;
    if workspace.state != WorkspaceState::Ready {
        return Err(Error::conflict("workspace_not_ready", "The workspace is not ready."));
    }
    let last = workspaces_setup_store::setup(tx.connection(), id)?;
    if last.is_some_and(|last| last.state == SetupState::Running) {
        return Err(Error::conflict("setup_running", "The setup script is still running."));
    }
    if start(tx, &workspace, limits)? {
        return Ok(());
    }
    Err(Error::conflict("no_setup_script", "Write a setup script for this repository first."))
}

/// False if there is no script.
fn start(tx: &mut Tx<'_>, workspace: &Workspace, limits: Limits) -> Result<bool> {
    let script = workspace.repository.map(|repository| script(tx.connection(), repository)).transpose()?;
    let Some(script) = script.flatten() else { return Ok(false) };
    let setup = Setup {
        state: SetupState::Running,
        terminal: TerminalId::generate(),
        wait: script.wait,
        exit: None,
        output: String::new(),
        failure: None,
    };
    let run = RunSetup { workspace: workspace.id, terminal: setup.terminal, script: script.script, limits };
    let command = send_command(tx, workspace.machine, RUN_SETUP, serde_json::to_value(run)?)?;
    workspaces_setup_store::begin(tx.connection(), workspace.id, &setup, command)?;
    publish(tx, workspace.id, &setup)?;
    Ok(true)
}
