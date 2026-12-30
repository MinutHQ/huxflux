use huxflux_agents::{NewAgent, agent, check_room, create_agent, is_active};
use huxflux_kernel::{AgentId, Error, Result, TaskId};
use huxflux_policy::{Attempted, Caller};
use huxflux_store::Tx;
use huxflux_tools::{Role, role, set_role};
use huxflux_workspaces::workspace;

use crate::{
    tasks_flow::{change, find, stepped, tell, who},
    tasks_model::{Assignee, Fields, NewWorker, TaskRecord},
    tasks_state::Step,
    tasks_store,
};

/// Gives the task to a worker, which starts on it. An earlier worker keeps its conversation but not the task.
pub fn assign_task(tx: &mut Tx<'_>, caller: Caller, id: TaskId, to: Assignee) -> Result<Attempted<AgentId>> {
    let task = find(tx.connection(), id)?;
    who(tx.connection(), caller)?.must_manage(&task)?;
    let fields = stepped(&task, Step::Assign)?;
    if !tasks_store::waits_for(tx.connection(), id)?.is_empty() {
        return Err(Error::conflict("task_not_ready", "The task waits for others that aren't done yet."));
    }
    let worker = match to {
        Assignee::Agent { agent } => {
            check_fits(tx, &task, agent)?;
            check_room(tx.connection(), task.project, Some(agent))?;
            agent
        }
        Assignee::New(new) => match create_agent(tx, caller, described(&task, new))? {
            Attempted::Done(id) => id,
            refused @ Attempted::NotAllowed(_) => return Ok(refused),
        },
    };
    // Before the message, because its turn starts with the tools of this role.
    let (role, project) = role(tx.connection(), worker)?;
    if role != Role::Leader {
        set_role(tx, worker, Role::WorkerWithTask, task.project.or(project))?;
    }
    let task = change(tx, &caller.name(), &task, Fields { worker: Some(worker), ..fields })?;
    let Fields { title, text, .. } = &task.fields;
    let hint = "This is a task in Huxflux. When it is finished or you are stuck, say so with `save_task`.";
    let first = [title.as_str(), text.trim(), hint].into_iter().filter(|part| !part.is_empty());
    tell(tx, &task, Some(caller), first.collect::<Vec<_>>().join("\n\n"))?;
    Ok(Attempted::Done(worker))
}

fn described(task: &TaskRecord, new: NewWorker) -> NewAgent {
    NewAgent {
        name: Some(task.fields.title.clone()),
        message: None,
        harness: new.harness,
        machine: new.machine,
        repository: task.fields.repository,
        base: new.base,
        project: task.project,
        direct: false,
        access: new.access,
        settings: new.settings,
    }
}

fn check_fits(tx: &Tx<'_>, task: &TaskRecord, worker: AgentId) -> Result<()> {
    let known = agent(tx.connection(), worker)?;
    if !is_active(tx.connection(), worker)? {
        return Err(Error::conflict("no_workspace", "The agent has no workspace to work in."));
    }
    if tasks_store::task_of(tx.connection(), worker)?.is_some_and(|other| other.id != task.id) {
        return Err(Error::conflict("worker_busy", "The agent works on another task."));
    }
    let (_, project) = role(tx.connection(), worker)?;
    if project.is_some() && project != task.project {
        return Err(Error::conflict("other_project", "The agent belongs to another project."));
    }
    let place = workspace(tx.connection(), known.workspace)?.and_then(|place| place.repository);
    if task.fields.repository.is_some() && place != task.fields.repository {
        return Err(Error::conflict("other_repository", "The agent works in another repository."));
    }
    Ok(())
}
