use huxflux_access::rights;
use huxflux_agents::change_repository;
use huxflux_kernel::{Error, RepositoryId, Result, TaskId};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    tasks_access::Who,
    tasks_choice::RepositoryChoice,
    tasks_flow::{change, check_dependencies, find, tell, who},
    tasks_issue::TaskIssue,
    tasks_model::{Fields, TaskChange, TaskRecord, check_content},
    tasks_state::Stage,
};

/// A worker that is on the task is told about its new text.
pub fn change_task(tx: &mut Tx<'_>, caller: Caller, id: TaskId, new: TaskChange) -> Result<()> {
    let task = find(tx.connection(), id)?;
    let who = who(tx.connection(), caller)?;
    who.must_manage(&task)?;
    if new.gates.is_some() && who != Who::User {
        return Err(Error::denied("user_only", "Only the user can choose the gates of a task."));
    }
    if let Who::Outside(id) = who {
        rights(tx.connection(), id)?.check_repository(new.repository)?;
    }
    let now = task.fields.clone();
    let choice = match (new.repository, who) {
        (None, _) => now.choice,
        (Some(_), Who::User) => Some(RepositoryChoice::ByUser),
        (Some(_), Who::Agent { .. } | Who::Outside(_)) => None,
    };
    let fields = Fields {
        title: new.title.unwrap_or(now.title),
        text: new.text.unwrap_or(now.text),
        repository: new.repository.or(now.repository),
        choice,
        depends_on: new.depends_on.unwrap_or(now.depends_on),
        gates: new.gates.unwrap_or(now.gates),
        ..now
    };
    save(tx, caller, who, &task, fields)
}

pub(crate) fn save(
    tx: &mut Tx<'_>,
    caller: Caller,
    who: Who,
    task: &TaskRecord,
    fields: Fields,
) -> Result<()> {
    let mut fields = check_content(fields)?;
    let was = &task.fields;
    if fields.repository != was.repository && was.stage != Stage::Open {
        move_worker(tx, caller, task, fields.repository)?;
    }
    if fields.depends_on != was.depends_on {
        check_dependencies(tx.connection(), who, task.id, &fields.depends_on)?;
    }
    let is_new_text = (&fields.title, &fields.text) != (&was.title, &was.text);
    if is_new_text && task.issue.as_ref().is_some_and(TaskIssue::decides_text) {
        let text = "The title and the text come from the issue. Change them in the issue tracker.";
        return Err(Error::conflict("issue_decides", text));
    }
    if is_new_text
        && was.stage == Stage::Open
        && fields.choice.as_ref().is_some_and(RepositoryChoice::is_from_text)
    {
        fields = Fields { repository: None, choice: Some(RepositoryChoice::Waiting), ..fields };
    }
    let is_news = is_new_text && was.stage.is_active();
    let task = change(tx, &caller.name(), task, fields)?;
    if is_news {
        let text =
            format!("Your task was changed. It is now:\n\n{}\n\n{}", task.fields.title, task.fields.text);
        tell(tx, &task, Some(caller), text)?;
    }
    Ok(())
}

/// For a worker that turns out to be in the wrong repository, before it has changed anything there.
fn move_worker(
    tx: &mut Tx<'_>,
    caller: Caller,
    task: &TaskRecord,
    repository: Option<RepositoryId>,
) -> Result<()> {
    match (task.fields.stage, task.fields.worker, repository) {
        (Stage::Working | Stage::Blocked, Some(worker), Some(repository)) => {
            change_repository(tx, caller, worker, repository)
        }
        _ => Err(Error::conflict("already_started", "The repository can't change any more.")),
    }
}
