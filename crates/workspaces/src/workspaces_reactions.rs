use huxflux_kernel::{CommandId, Error, MachineId, Result, WorkspaceId};
use huxflux_protocol::{
    COMMAND_DONE, COMMAND_FAILED, Published, RunnerEvent, WORKSPACE_BROWSER, WORKSPACE_CHANGES,
    WORKSPACE_LINE, WORKSPACE_PROCESSES, WORKSPACE_PUBLISHED, WorkspaceBrowser, WorkspaceLine,
    WorkspacePrepared, WorkspaceProcesses, WorkspacePublished,
};
use huxflux_store::{NewEvent, Tx};

use crate::{
    workspaces_changes::{changes_reported, prepared},
    workspaces_merges::merge_ended,
    workspaces_model::{Reply, Workspace, WorkspaceState, after_reply},
    workspaces_queries::work_in,
    workspaces_saved_store,
    workspaces_setup::ended,
    workspaces_setup_store, workspaces_store,
};

/// Handles what the runner says about workspaces. Returns the workspace if its state changed, or if its setup
/// has ended.
pub fn react(tx: &mut Tx<'_>, machine: MachineId, event: &RunnerEvent) -> Result<Option<Workspace>> {
    if event.kind == WORKSPACE_LINE {
        return line_reported(tx, machine, event.content()?).map(|()| None);
    }
    if event.kind == WORKSPACE_PUBLISHED {
        return published(tx, machine, &event.content()?).map(|()| None);
    }
    if event.kind == WORKSPACE_CHANGES {
        return changes_reported(tx, machine, event.content()?).map(|()| None);
    }
    if event.kind == WORKSPACE_BROWSER {
        return browser_reported(tx, machine, event.content()?).map(|()| None);
    }
    if event.kind == WORKSPACE_PROCESSES {
        return processes_reported(tx, machine, event.content()?).map(|()| None);
    }
    let (Some(command), COMMAND_DONE | COMMAND_FAILED) = (event.command, event.kind.as_str()) else {
        return Ok(None);
    };
    if let Some(merge) = workspaces_store::merge_by(tx.connection(), machine, command)? {
        return merge_ended(tx, merge, event).map(|()| None);
    }
    if let Some((id, setup)) = workspaces_setup_store::setup_by(tx.connection(), machine, command)? {
        ended(tx, id, setup, event)?;
        return workspaces_store::workspace(tx.connection(), id);
    }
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
    match workspace.state {
        WorkspaceState::Ready => {
            // From now on, the machine has the newest work.
            workspaces_saved_store::forget_moment(tx.connection(), workspace.id)?;
            prepared(tx, &workspace)?;
        }
        WorkspaceState::Removed => workspaces_store::forget_changes(tx.connection(), workspace.id)?,
        _ => {}
    }
    Ok(Some(workspace))
}

fn line_reported(tx: &mut Tx<'_>, machine: MachineId, reported: WorkspaceLine) -> Result<()> {
    let WorkspaceLine { workspace, line, operation } = reported;
    let known = on_machine(tx, machine, workspace)?;
    if let Some(line) = &line {
        workspaces_store::add_line(tx.connection(), workspace, line)?;
    }
    if (&known.line, &known.operation) == (&line, &operation) {
        return Ok(());
    }
    let workspace = Workspace { line, operation, ..known };
    workspaces_store::save_line(tx.connection(), &workspace)?;
    publish(tx, &workspace, "workspace.line_changed")
}

/// Only for clients that want to show it. What is true now is what the machine says when they look.
fn browser_reported(tx: &mut Tx<'_>, machine: MachineId, reported: WorkspaceBrowser) -> Result<()> {
    let id = on_machine(tx, machine, reported.workspace)?.id;
    let kind = if reported.is_open { "workspace.browser_opened" } else { "workspace.browser_closed" };
    tx.publish(NewEvent {
        topic: format!("workspace:{id}"),
        kind,
        actor: None,
        data: serde_json::json!({ "id": id }),
    })
}

/// Like the browser, only a sign to look. Names and commands can be private, so they are in no event.
fn processes_reported(tx: &mut Tx<'_>, machine: MachineId, reported: WorkspaceProcesses) -> Result<()> {
    let WorkspaceProcesses { workspace, running, ports, left_running } = reported;
    let id = on_machine(tx, machine, workspace)?.id;
    tx.publish(NewEvent {
        topic: format!("workspace:{id}"),
        kind: "workspace.processes_changed",
        actor: None,
        data: serde_json::json!({ "id": id, "running": running, "ports": ports, "left_running": left_running }),
    })
}

/// The machine repeats everything it knows of, so most of it isn't new.
fn published(tx: &mut Tx<'_>, machine: MachineId, reported: &WorkspacePublished) -> Result<()> {
    let id = on_machine(tx, machine, reported.workspace)?.id;
    let (connection, at_ms) = (tx.connection(), tx.now().as_millisecond());
    let mut is_new = false;
    for line in &reported.other_lines {
        is_new |= workspaces_store::add_line(connection, id, line)?;
    }
    for Published { address, line, commits } in &reported.published {
        for commit in commits.iter().rev() {
            let line = line.as_deref();
            is_new |= workspaces_store::add_published(connection, id, address, line, commit, at_ms)?;
        }
    }
    if !is_new {
        return Ok(());
    }
    tx.publish(NewEvent {
        topic: format!("workspace:{id}"),
        kind: "workspace.published",
        actor: None,
        data: serde_json::to_value(work_in(tx.connection(), id)?)?,
    })
}

/// Without this check, a machine could report about work on another one.
fn on_machine(tx: &Tx<'_>, machine: MachineId, id: WorkspaceId) -> Result<Workspace> {
    workspaces_store::workspace(tx.connection(), id)?
        .filter(|known| known.machine == machine)
        .ok_or_else(|| Error::not_found("workspace_not_found", "This machine has no such workspace."))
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
