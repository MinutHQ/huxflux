use huxflux_agents::{NewAgent, agent, check_room, create_agent, is_active};
use huxflux_kernel::{AgentId, Error, RepositoryId, Result, TaskId};
use huxflux_policy::{Attempted, Caller};
use huxflux_store::Tx;
use huxflux_tools::{Role, role, set_role};
use huxflux_workspaces::workspace;
use rusqlite::Connection;

use crate::{
    tasks_choice::{RepositoryChoice, check_settled},
    tasks_flow::{change, find, stepped, tell, who},
    tasks_model::{Assignee, Fields, NewWorker, Task, TaskRecord},
    tasks_queries,
    tasks_state::Step,
    tasks_store,
};

/// Refuses a start for a reason that tasks don't know, such as work that is still being merged.
pub type MayStart = fn(&Connection, &Task) -> Result<()>;

/// Gives the task to a worker, which starts on it. An earlier worker keeps its conversation but not the task.
pub fn assign_task(
    tx: &mut Tx<'_>,
    caller: Caller,
    id: TaskId,
    to: Assignee,
    may_start: MayStart,
) -> Result<Attempted<AgentId>> {
    let task = find(tx.connection(), id)?;
    who(tx.connection(), caller)?.must_manage(&task)?;
    let fields = stepped(&task, Step::Assign)?;
    if !tasks_store::waits_for(tx.connection(), id)?.is_empty() {
        return Err(Error::conflict("task_not_ready", "The task waits for others that aren't done yet."));
    }
    may_start(tx.connection(), &tasks_queries::task(tx.connection(), id)?.task)?;
    let (repository, choice) = place(tx, caller, &task, &to)?;
    let fields = Fields { repository, choice, ..fields };
    let worker = match to {
        Assignee::Agent { agent } => {
            check_fits(tx, &task, repository, agent)?;
            check_room(tx.connection(), task.project, Some(agent))?;
            agent
        }
        Assignee::New(new) => match create_agent(tx, caller, described(&task, repository, new))? {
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
    let hint = "This is a task in Huxflux. When it is finished or you are stuck, say so with `save_task`.";
    tell(tx, &task, Some(caller), format!("{}\n\n{hint}", content(&task.fields)))?;
    Ok(Attempted::Done(worker))
}

/// The link comes last, unless the text has it already.
fn content(Fields { title, text, link, .. }: &Fields) -> String {
    let link = link.as_deref().filter(|link| !title.contains(link) && !text.contains(link));
    let parts = [title.trim(), text.trim(), link.unwrap_or_default()];
    parts.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n\n")
}

/// Where it will be worked on, and how that was chosen.
fn place(
    tx: &Tx<'_>,
    caller: Caller,
    task: &TaskRecord,
    to: &Assignee,
) -> Result<(Option<RepositoryId>, Option<RepositoryChoice>)> {
    let Fields { repository, choice, .. } = &task.fields;
    let chosen_by = if caller == Caller::User { Some(RepositoryChoice::ByUser) } else { None };
    match to {
        Assignee::New(NewWorker { repository: Some(named), .. }) => Ok((Some(*named), chosen_by)),
        Assignee::New(_) => {
            check_settled(choice.as_ref())?;
            Ok((*repository, choice.clone()))
        }
        // Whoever chooses this agent chooses its repository too.
        Assignee::Agent { agent: id } if check_settled(choice.as_ref()).is_err() => {
            let place = workspace(tx.connection(), agent(tx.connection(), *id)?.workspace)?;
            let repository = place.and_then(|place| place.repository);
            Ok((repository, chosen_by.filter(|_| repository.is_some())))
        }
        Assignee::Agent { .. } => Ok((*repository, choice.clone())),
    }
}

fn described(task: &TaskRecord, repository: Option<RepositoryId>, new: NewWorker) -> NewAgent {
    NewAgent {
        name: Some(task.fields.title.clone()),
        message: None,
        harness: new.harness,
        account: new.account,
        machine: new.machine,
        repository,
        base: new.base,
        project: task.project,
        direct: false,
        access: new.access,
        settings: new.settings,
    }
}

fn check_fits(
    tx: &Tx<'_>,
    task: &TaskRecord,
    repository: Option<RepositoryId>,
    worker: AgentId,
) -> Result<()> {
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
    if repository.is_some() && place != repository {
        return Err(Error::conflict("other_repository", "The agent works in another repository."));
    }
    Ok(())
}
