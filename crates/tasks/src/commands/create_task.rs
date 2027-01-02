use huxflux_access::rights;
use huxflux_kernel::{Error, Link, Result, TaskId};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    tasks_access::Who,
    tasks_choice::RepositoryChoice,
    tasks_flow::{check_dependencies, created, who},
    tasks_model::{Fields, NewTask, TaskRecord, check_content},
    tasks_state::Stage,
    tasks_store,
};

/// Never starts a worker. An agent's task belongs to its own project, and to its repository unless a leader names another.
pub fn create_task(tx: &mut Tx<'_>, caller: Caller, new: NewTask) -> Result<TaskId> {
    let who = who(tx.connection(), caller)?;
    let choice = match who {
        Who::User if new.repository.is_some() => Some(RepositoryChoice::ByUser),
        Who::User if new.choose_repository => Some(RepositoryChoice::Waiting),
        _ => None,
    };
    let (project, repository) = match who {
        Who::User => (new.project, new.repository),
        Who::Outside(id) => {
            rights(tx.connection(), id)?.check_repository(new.repository)?;
            (None, new.repository)
        }
        Who::Agent { project, repository, .. } => (project, new.repository.or(repository)),
    };
    if new.repository.is_some() {
        who.must_choose_repositories()?;
    }
    if !new.gates.is_empty() && who != Who::User {
        return Err(Error::denied("user_only", "Only the user can choose the gates of a task."));
    }
    let link = Link::given_or_in(new.link.as_deref(), &format!("{}\n{}", new.title, new.text))?;
    let fields = check_content(Fields {
        link: link.map(|link| link.url),
        title: new.title,
        text: new.text,
        repository,
        choice,
        depends_on: new.depends_on,
        gates: new.gates,
        stage: Stage::Open,
        worker: None,
        blocked: None,
    })?;
    let id = TaskId::generate();
    check_dependencies(tx.connection(), who, id, &fields.depends_on)?;
    let created_at_ms = tx.now().as_millisecond();
    let mut task = TaskRecord { id, number: 0, project, created_by: caller.name(), created_at_ms, fields };
    task.number = tasks_store::add_task(tx.connection(), &task)?;
    created(tx, &task)?;
    Ok(id)
}
