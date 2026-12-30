use huxflux_agents::{agent, reach};
use huxflux_kernel::{Error, Result, TaskId};
use huxflux_machines::send_command;
use huxflux_policy::Caller;
use huxflux_protocol::{RUN_GATES, RunGates};
use huxflux_store::Tx;
use huxflux_workspaces::{WorkspaceState, workspace};

use crate::{
    tasks_checks::{Check, CheckState, commands},
    tasks_flow::{change, find, save_check, stepped, who},
    tasks_model::task_not_found,
    tasks_state::Step,
    tasks_store::{self, CheckRecord},
};

/// Says that the work is finished. The gates decide whether that is true.
pub fn check_task(tx: &mut Tx<'_>, caller: Caller, id: TaskId) -> Result<()> {
    let task = find(tx.connection(), id)?;
    who(tx.connection(), caller)?.must_take_part(&task)?;
    let fields = stepped(&task, Step::Check)?;
    let worker = agent(tx.connection(), task.fields.worker.ok_or_else(task_not_found)?)?;
    let ready = workspace(tx.connection(), worker.workspace)?
        .is_some_and(|workspace| workspace.state == WorkspaceState::Ready);
    if !ready {
        return Err(Error::conflict("workspace_not_ready", "The worker's workspace is not ready."));
    }
    let gates = match task.project {
        Some(project) if task.fields.gates.is_empty() => {
            tasks_store::project_gates(tx.connection(), project)?
        }
        _ => task.fields.gates.clone(),
    };
    // Also without any command, because the review is of exactly one revision.
    let run = RunGates {
        workspace: worker.workspace,
        gates: commands(&gates),
        limits: reach(tx.connection(), worker.id)?,
    };
    let command = send_command(tx, worker.machine, RUN_GATES, serde_json::to_value(run)?)?;
    let last = tasks_store::last_check(tx.connection(), id)?;
    let record = CheckRecord {
        task: id,
        workspace: worker.workspace,
        machine: worker.machine,
        command,
        gates,
        check: Check {
            round: last.map_or(1, |last| last.check.round + 1),
            state: CheckState::Running,
            revision: None,
            results: Vec::new(),
            artifacts: Vec::new(),
            problem: None,
            started_at_ms: tx.now().as_millisecond(),
        },
    };
    change(tx, &caller.name(), &task, fields)?;
    save_check(tx, &record)
}
