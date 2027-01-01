//! What agents can do with tasks. The commands decide what is allowed, not these.

use std::{collections::BTreeSet, fmt::Write as _};

use huxflux_agents::{Wanted, agent, choice_for};
use huxflux_kernel::{Error, RepositoryId, Result, TaskId};
use huxflux_policy::{Attempted, Caller};
use huxflux_store::Tx;
use huxflux_tools::{Definition, Role, Tool};
use huxflux_workspaces::{Repository, repositories};
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    commands::{
        assign_task::{MayStart, assign_task},
        block_task::block_task,
        change_task::change_task,
        check_task::check_task,
        close_task::close_task,
        comment_task::comment_task,
        continue_task::continue_task,
        create_task::create_task,
        order_task::order_task,
        reopen_task::reopen_task,
    },
    tasks_choice::{RepositoryChoice, RepositoryOption},
    tasks_flow::{find, who},
    tasks_model::{Assignee, NewTask, NewWorker, Task, TaskChange, task_not_found},
    tasks_queries::{asking, describe, task},
    tasks_store,
};

const COMMENTS: usize = 20;
const FINISHED: u32 = 50;

/// The tools for tasks, for every role.
pub fn tools(may_start: MayStart) -> Vec<Box<dyn Tool>> {
    vec![Box::new(ListTasks), Box::new(SaveTask { may_start })]
}

struct ListTasks;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Listed {
    task: Option<u32>,
    #[serde(default)]
    finished: bool,
}

struct SaveTask {
    may_start: MayStart,
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Move {
    Finished,
    Blocked,
    Working,
    Closed,
    Open,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    task: Option<u32>,
    title: Option<String>,
    text: Option<String>,
    link: Option<String>,
    after: Option<Vec<u32>>,
    before: Option<u32>,
    state: Option<Move>,
    comment: Option<String>,
    assign: Option<String>,
    repository: Option<String>,
}

fn read<'a, T: Deserialize<'a>>(arguments: &'a Value) -> Result<T> {
    T::deserialize(arguments).map_err(|error| Error::invalid("invalid_arguments", error.to_string()))
}

impl Tool for ListTasks {
    fn definition(&self) -> Definition {
        Definition {
            name: "list_tasks".into(),
            description: "Lists the tasks you can see, or one of them in full.".into(),
            input: json!({ "type": "object", "properties": {
                "task": { "type": "integer", "description": "Number of the one to show in full" },
                "finished": { "type": "boolean", "description": "List finished ones instead" },
            }}),
            roles: Role::ALL.into(),
        }
    }

    fn call(&self, tx: &mut Tx<'_>, caller: Caller, arguments: Value) -> Result<Attempted<String>> {
        let Listed { task: number, finished } = read(&arguments)?;
        let connection = tx.connection();
        if let Some(number) = number {
            return in_full(connection, visible(connection, caller, number)?).map(Attempted::Done);
        }
        let who = who(connection, caller)?;
        let records = if finished {
            tasks_store::finished(connection, None, FINISHED)?
        } else {
            tasks_store::unfinished(connection)?
        };
        let mut text = String::new();
        for record in records.into_iter().filter(|record| who.sees(record)) {
            let own = who.works_on(&record);
            let task = describe(connection, record, &BTreeSet::new())?;
            writeln!(text, "{}", line(connection, &task, own)?).ok();
        }
        Ok(Attempted::Done(if text.is_empty() { "There are no tasks.".into() } else { text }))
    }
}

/// Agents use names. With an owner in front, it is the end of the address.
pub fn repository_named(connection: &Connection, name: &str) -> Result<RepositoryId> {
    let all = repositories(connection)?;
    let is_it = |known: &&Repository| {
        let around = known.url.as_deref().and_then(|url| url.rsplit_once(name));
        let ends = |after: &str| after.is_empty() || after.starts_with('.');
        let has_it = around.is_some_and(|(before, after)| before.ends_with(['/', ':']) && ends(after));
        known.name == name || (name.contains('/') && has_it)
    };
    let mut found = all.iter().filter(is_it);
    match (found.next(), found.next()) {
        (Some(one), None) => Ok(one.id),
        (Some(_), Some(_)) => {
            Err(Error::invalid("several_repositories", "Several have this name. Put the owner in front."))
        }
        _ => {
            let names: Vec<_> = all.iter().map(|known| known.name.as_str()).collect();
            Err(Error::invalid("unknown_repository", format!("There are these: {}.", names.join(", "))))
        }
    }
}

/// What a leader has to know before it assigns the task.
fn choice_note(connection: &Connection, choice: &RepositoryChoice) -> Result<Option<String>> {
    let (what, options) = match choice {
        RepositoryChoice::Waiting => return Ok(Some("its repository is being chosen".into())),
        RepositoryChoice::Likely { options, .. } => {
            ("confirm its `repository`, probably the first of", options)
        }
        RepositoryChoice::Ask { options } => ("needs a `repository`, such as", options),
        RepositoryChoice::Known { .. } | RepositoryChoice::ByUser => return Ok(None),
    };
    let all = repositories(connection)?;
    let name = |option: &RepositoryOption| all.iter().find(|known| known.id == option.repository);
    let names: Vec<_> = options.iter().filter_map(name).take(3).map(|known| known.name.as_str()).collect();
    Ok(Some(format!("{what} {}", names.join(", "))))
}

/// `#4 planned: Write the docs (after #2, #3)`
fn line(connection: &Connection, task: &Task, own: bool) -> Result<String> {
    let mut notes = Vec::new();
    if own {
        notes.push("yours".into());
    } else if let Some(worker) = &task.worker {
        notes.push(format!("worker: {}", worker.name));
    }
    if !task.waits_for.is_empty() {
        let mut numbers = Vec::new();
        for id in &task.waits_for {
            numbers.push(format!("#{}", find(connection, *id)?.number));
        }
        notes.push(format!("after {}", numbers.join(", ")));
    }
    if task.worker.is_none()
        && let Some(choice) = &task.repository_choice
    {
        notes.extend(choice_note(connection, choice)?);
    }
    if let Some(blocked) = &task.blocked {
        notes.push(blocked.reason.clone());
    }
    if let Some(id) = task.link.as_ref().and_then(|link| link.id.as_ref()) {
        notes.push(format!("ticket {id}"));
    }
    let notes = if notes.is_empty() { String::new() } else { format!(" ({})", notes.join("; ")) };
    Ok(format!("#{} {}: {}{notes}", task.number, task.state.as_str(), task.title))
}

fn in_full(connection: &Connection, id: TaskId) -> Result<String> {
    let details = task(connection, id)?;
    let mut text = line(connection, &details.task, false)?;
    if let Some(worker) = &details.task.worker {
        write!(text, "\nWorker: {}", worker.agent).ok();
    }
    if let Some(link) = &details.task.link {
        write!(text, "\nLink: {}", link.url).ok();
    }
    if !details.text.is_empty() {
        write!(text, "\n\n{}", details.text).ok();
    }
    if let Some(check) = &details.task.check {
        let problem = check.problem.as_deref().unwrap_or_default();
        write!(text, "\n\nLast check: {} {problem}", check.state.as_str()).ok();
    }
    let hidden = details.comments.len().saturating_sub(COMMENTS);
    if hidden > 0 {
        write!(text, "\n\n({hidden} older comments)").ok();
    }
    for comment in details.comments.iter().skip(hidden) {
        write!(text, "\n\n{} wrote: {}", comment.author, comment.text).ok();
    }
    Ok(text)
}

fn visible(connection: &Connection, caller: Caller, number: u32) -> Result<TaskId> {
    let task = tasks_store::task_with_number(connection, number)?.ok_or_else(task_not_found)?;
    if who(connection, caller)?.sees(&task) { Ok(task.id) } else { Err(task_not_found()) }
}

impl Tool for SaveTask {
    fn definition(&self) -> Definition {
        let text = |description: &str| json!({ "type": "string", "description": description });
        Definition {
            name: "save_task".into(),
            description: "Changes a task, or creates one if you give a title and no `task`. Without both, it is \
                          your own task. `finished` starts its checks: save your work in version control first, \
                          then end your turn. Creating a task starts nobody."
                .into(),
            input: json!({ "type": "object", "properties": {
                "task": { "type": "integer", "description": "Its number" },
                "title": { "type": "string" },
                "text": text("Everything the worker needs to know"),
                "link": text("Such as its ticket"),
                "after": {
                    "type": "array", "items": { "type": "integer" },
                    "description": "Tasks that must be done first",
                },
                "state": { "enum": ["finished", "blocked", "working", "closed", "open"] },
                "comment": text("A remark. With `blocked`, what you need. With `working`, the solution."),
                "before": { "type": "integer", "description": "Leaders: move it before this task" },
                "repository": text("Leaders: name of the one it belongs in"),
                "assign": text("Leaders: `new`, `me` or a worker's ID. Alone, or with `repository`."),
            }}),
            roles: Role::ALL.into(),
        }
    }

    fn call(&self, tx: &mut Tx<'_>, caller: Caller, arguments: Value) -> Result<Attempted<String>> {
        let mut saved: Saved = read(&arguments)?;
        if saved.assign.is_some() {
            return assign(tx, caller, &saved, self.may_start);
        }
        let after = match saved.after.take() {
            Some(numbers) => Some(
                numbers
                    .into_iter()
                    .map(|number| visible(tx.connection(), caller, number))
                    .collect::<Result<BTreeSet<_>>>()?,
            ),
            None => None,
        };
        let repository =
            saved.repository.as_deref().map(|name| repository_named(tx.connection(), name)).transpose()?;
        let id = match (saved.task, saved.title.take()) {
            (None, Some(title)) => {
                let text = saved.text.take().unwrap_or_default();
                let depends_on = after.unwrap_or_default();
                create_task(
                    tx,
                    caller,
                    NewTask {
                        title,
                        text,
                        link: saved.link.take(),
                        repository,
                        depends_on,
                        ..NewTask::default()
                    },
                )?
            }
            (number, title) => {
                let id = target(tx.connection(), caller, number)?;
                let text = saved.text.take();
                let link = saved.link.take();
                let change = TaskChange { title, text, link, repository, depends_on: after, gates: None };
                if change != TaskChange::default() {
                    change_task(tx, caller, id, change)?;
                }
                id
            }
        };
        if let Some(before) = saved.before {
            let before = visible(tx.connection(), caller, before)?;
            order_task(tx, caller, id, Some(before))?;
        }
        move_task(tx, caller, id, &saved)?;
        let record = find(tx.connection(), id)?;
        let own = who(tx.connection(), caller)?.works_on(&record);
        let asking = asking(tx.connection())?;
        let task = describe(tx.connection(), record, &asking)?;
        Ok(Attempted::Done(format!("Saved. {}", line(tx.connection(), &task, own)?)))
    }
}

fn move_task(tx: &mut Tx<'_>, caller: Caller, id: TaskId, saved: &Saved) -> Result<()> {
    let comment = saved.comment.as_deref();
    match saved.state {
        Some(Move::Blocked) => return block_task(tx, caller, id, comment.unwrap_or_default()),
        Some(Move::Working) => return continue_task(tx, caller, id, comment),
        Some(Move::Finished) => check_task(tx, caller, id)?,
        Some(Move::Closed) => close_task(tx, caller, id)?,
        Some(Move::Open) => reopen_task(tx, caller, id)?,
        None => {}
    }
    if let Some(comment) = comment {
        comment_task(tx, caller, id, comment)?;
    }
    Ok(())
}

fn target(connection: &Connection, caller: Caller, number: Option<u32>) -> Result<TaskId> {
    let Caller::Agent(subject) = caller else { return Err(task_not_found()) };
    if let Some(number) = number {
        return visible(connection, caller, number);
    }
    let own = tasks_store::task_of(connection, subject.agent)?;
    own.map(|task| task.id).ok_or_else(|| Error::not_found("no_own_task", "You have no task. Say which one."))
}

/// Alone, because it can need the user's approval. The agent then repeats the call, which must not repeat the rest.
fn assign(tx: &mut Tx<'_>, caller: Caller, saved: &Saved, may_start: MayStart) -> Result<Attempted<String>> {
    let Saved {
        task: Some(number),
        title: None,
        text: None,
        link: None,
        after: None,
        before: None,
        state: None,
        ..
    } = saved
    else {
        return Err(Error::invalid("assign_alone", "To assign, give only `task` and `assign`."));
    };
    let (Caller::Agent(subject), None) = (caller, &saved.comment) else {
        return Err(Error::invalid("assign_alone", "To assign, give only `task` and `assign`."));
    };
    let id = visible(tx.connection(), caller, *number)?;
    let to = match saved.assign.as_deref().unwrap_or_default() {
        "me" => Assignee::Agent { agent: subject.agent },
        "new" => {
            let repository = saved.repository.as_deref();
            let repository = repository.map(|name| repository_named(tx.connection(), name)).transpose()?;
            let own = agent(tx.connection(), subject.agent)?;
            let choice = choice_for(tx.connection(), subject.agent, Wanted::default())?;
            let settings = choice.settings();
            Assignee::New(NewWorker {
                harness: choice.harness,
                account: choice.account,
                machine: own.machine,
                repository,
                base: None,
                settings,
                access: None,
            })
        }
        worker => Assignee::Agent {
            agent: worker
                .parse()
                .map_err(|_| Error::invalid("invalid_worker", "Assign to `new`, `me` or a worker's ID."))?,
        },
    };
    Ok(match assign_task(tx, caller, id, to, may_start)? {
        Attempted::Done(worker) => Attempted::Done(format!("#{number} is assigned to {worker}.")),
        Attempted::NotAllowed(decision) => Attempted::NotAllowed(decision),
    })
}
