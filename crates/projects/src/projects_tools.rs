//! What leaders can do with their project. The commands decide what is allowed, not these.

use std::{collections::BTreeMap, fmt::Write as _};

use huxflux_agents::{
    Delivery, NewAgent, NewMessage, agent, create_agent, is_active, send_message, stop_agent, user_message,
};
use huxflux_kernel::{AgentId, Error, Result};
use huxflux_policy::{Action, Attempted, Author, Caller, Evidence, Terms, record_grant};
use huxflux_store::Tx;
use huxflux_tasks::{Assignee, Gate, NewWorker, assign_task, task, task_of, task_with_number};
use huxflux_tools::{Definition, Role, Tool};
use huxflux_workspaces::workspace;
use jiff::Timestamp;
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    commands::{
        merge_into::{Work, merge_into},
        start_project::start_project,
    },
    projects_flow::led_by,
    projects_merging::waits_for_merge,
    projects_model::{ProjectMergeState, ProjectState, Proposal, limits},
    projects_queries::project,
};

/// `start_project` is for every agent, and the others are for leaders.
pub fn tools() -> Vec<Box<dyn Tool>> {
    vec![
        Box::new(StartProject),
        Box::new(GetProject),
        Box::new(StartWorker),
        Box::new(MessageWorker),
        Box::new(StopWorker),
        Box::new(MergeWork),
        Box::new(RecordGrant),
    ]
}

fn read<'a, T: Deserialize<'a>>(arguments: &'a Value) -> Result<T> {
    T::deserialize(arguments).map_err(|error| Error::invalid("invalid_arguments", error.to_string()))
}

fn text(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}

fn for_leaders(name: &str, description: &str, properties: &Value, required: &[&str]) -> Definition {
    Definition {
        name: name.into(),
        description: description.into(),
        input: json!({ "type": "object", "properties": properties, "required": required }),
        roles: vec![Role::Leader],
    }
}

struct StartProject;

impl Tool for StartProject {
    fn definition(&self) -> Definition {
        let description = "Proposes a project that you lead, for work that needs several workers. If you lead \
                           one, proposes other limits for it. The user approves it.";
        Definition {
            name: "start_project".into(),
            description: description.into(),
            input: json!({ "type": "object", "properties": {
                "name": { "type": "string" },
                "goal": { "type": "string" },
                "workers": { "type": "integer", "description": "The most that work at once" },
                "tokens": { "type": "integer", "description": "The most that all may use together" },
            }, "required": ["name", "goal", "workers"] }),
            roles: Role::ALL.into(),
        }
    }

    fn call(&self, tx: &mut Tx<'_>, caller: Caller, arguments: Value) -> Result<Attempted<String>> {
        let proposal: Proposal = read(&arguments)?;
        Ok(match start_project(tx, caller, &proposal)? {
            Attempted::Done((_, ProjectState::Active))
                if led_by(tx.connection(), caller)?.0.proposal.is_none() =>
            {
                Attempted::Done(
                    "Started. End your turn, and you get a message with what you need to lead it.".into(),
                )
            }
            Attempted::Done(_) => Attempted::Done(
                "Proposed. The user has to approve it, and you will get a message. Until then, you can plan \
                 with `save_task` or end your turn."
                    .into(),
            ),
            Attempted::NotAllowed(decision) => Attempted::NotAllowed(decision),
        })
    }
}

struct GetProject;

impl Tool for GetProject {
    fn definition(&self) -> Definition {
        for_leaders("get_project", "Shows your project: limits, workers and merges.", &json!({}), &[])
    }

    fn call(&self, tx: &mut Tx<'_>, caller: Caller, _: Value) -> Result<Attempted<String>> {
        let id = led_by(tx.connection(), caller)?.0.id;
        Ok(Attempted::Done(described(tx.connection(), id)?))
    }
}

fn described(connection: &Connection, id: huxflux_kernel::ProjectId) -> Result<String> {
    let project = project(connection, id)?;
    let mut text = format!(
        "{} ({})\n{}\n\nLimits: {}. Used: {} tokens.",
        project.name,
        project.state.as_str(),
        project.goal,
        limits(project.workers, project.tokens),
        project.used.new
    );
    let checks = project.gates.iter().map(|gate| match gate {
        Gate::Command(gate) => gate.name.as_str(),
        Gate::Review => "the user's review",
    });
    let checks: Vec<_> = checks.collect();
    let checks = if checks.is_empty() { "the user's review".into() } else { checks.join(", ") };
    write!(text, "\nFinished tasks have to pass: {checks}.").ok();
    if let Some(wanted) = &project.proposal {
        let wanted = limits(Some(wanted.workers), wanted.tokens);
        write!(text, "\nWaits for the user's answer to: {wanted}.").ok();
    }
    for id in project.agents.iter().filter(|id| **id != project.leader) {
        if is_active(connection, *id)? {
            write!(text, "\nWorker {}", worker(connection, *id)?).ok();
        }
    }
    for line in &project.lines {
        write!(text, "\nFinished work comes together in {}.", line.line).ok();
    }
    for merge in &project.merges {
        let what = match merge.task {
            Some(id) => format!("#{}", task(connection, id)?.task.number),
            None => merge.revision.clone(),
        };
        let problem = merge.problem.as_deref().unwrap_or_default();
        write!(text, "\nMerge of {what} into {}: {} {problem}", merge.line, merge.state.as_str()).ok();
    }
    Ok(text)
}

/// `agt_… "Dark mode": working on #4`
fn worker(connection: &Connection, id: AgentId) -> Result<String> {
    let known = agent(connection, id)?;
    let own = match task_of(connection, id)? {
        Some(own) => format!(" on #{}", task(connection, own)?.task.number),
        None => String::new(),
    };
    let activity = serde_json::to_value(known.activity)?;
    Ok(format!("{id} \"{}\": {}{own}", known.name, activity.as_str().unwrap_or_default()))
}

struct StartWorker;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Started {
    task: Option<u32>,
    name: Option<String>,
    message: Option<String>,
}

impl Tool for StartWorker {
    fn definition(&self) -> Definition {
        let properties = json!({
            "task": { "type": "integer", "description": "Number of the task it works on" },
            "name": text("Without a task: a short name"),
            "message": text("Without a task: everything it needs to know"),
        });
        let description = "Starts a worker with a workspace of its own, on a task or with a message. You are \
                           told when it has finished, so never wait for it.";
        for_leaders("start_worker", description, &properties, &[])
    }

    fn call(&self, tx: &mut Tx<'_>, caller: Caller, arguments: Value) -> Result<Attempted<String>> {
        let (project, subject) = led_by(tx.connection(), caller)?;
        let own = agent(tx.connection(), subject.agent)?;
        let (harness, machine) = (own.harness, own.machine);
        let started = match read(&arguments)? {
            Started { task: Some(number), name: None, message: None } => {
                let id = task_with_number(tx.connection(), project.id, number)?;
                if waits_for_merge(tx.connection(), project.id, &task(tx.connection(), id)?.task)? {
                    let text = "What it builds on is still being merged. You are told when that is done.";
                    return Err(Error::conflict("not_merged_yet", text));
                }
                let new = NewWorker { harness, machine, base: None, settings: BTreeMap::new() };
                assign_task(tx, caller, id, Assignee::New(new))?
            }
            Started { task: None, name, message: Some(text) } => {
                let place = workspace(tx.connection(), own.workspace)?;
                let new = NewAgent {
                    name,
                    message: Some(NewMessage { text, ..NewMessage::default() }),
                    harness,
                    machine,
                    repository: place.and_then(|place| place.repository),
                    base: None,
                    project: Some(project.id),
                    direct: false,
                    settings: BTreeMap::new(),
                };
                create_agent(tx, caller, new)?
            }
            Started { .. } => {
                return Err(Error::invalid("task_or_message", "Give either `task` or `message`."));
            }
        };
        Ok(match started {
            Attempted::Done(id) => Attempted::Done(format!("Started {id}.")),
            Attempted::NotAllowed(decision) => Attempted::NotAllowed(decision),
        })
    }
}

struct MessageWorker;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Said {
    worker: AgentId,
    message: String,
}

impl Tool for MessageWorker {
    fn definition(&self) -> Definition {
        let properties = json!({ "worker": text("Its ID"), "message": { "type": "string" } });
        let description = "Writes to a worker, also while it works. You are told when it has answered.";
        for_leaders("message_worker", description, &properties, &["worker", "message"])
    }

    fn call(&self, tx: &mut Tx<'_>, caller: Caller, arguments: Value) -> Result<Attempted<String>> {
        led_by(tx.connection(), caller)?;
        let Said { worker, message: text } = read(&arguments)?;
        let new = NewMessage { text, delivery: Delivery::ThisTurn, ..NewMessage::default() };
        send_message(tx, caller, worker, new)?;
        Ok(Attempted::Done("Sent.".into()))
    }
}

struct StopWorker;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Stopped {
    worker: AgentId,
}

impl Tool for StopWorker {
    fn definition(&self) -> Definition {
        let properties = json!({ "worker": text("Its ID") });
        let description = "Ends what a worker does now. It keeps its task and its work.";
        for_leaders("stop_worker", description, &properties, &["worker"])
    }

    fn call(&self, tx: &mut Tx<'_>, caller: Caller, arguments: Value) -> Result<Attempted<String>> {
        led_by(tx.connection(), caller)?;
        stop_agent(tx, caller, read::<Stopped>(&arguments)?.worker)?;
        Ok(Attempted::Done("Stopped.".into()))
    }
}

struct MergeWork;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Merged {
    task: Option<u32>,
    revision: Option<String>,
    into: Option<String>,
}

impl Tool for MergeWork {
    fn definition(&self) -> Definition {
        let properties = json!({
            "task": { "type": "integer", "description": "Number of a task that is done" },
            "revision": text("Your own saved work, as a full commit ID"),
            "into": text("Another line, such as `main`. By default, the project's own."),
        });
        let description = "Merges a finished task or your own work. Tasks that pass their checks are merged \
                           into the project's line by themselves. You are told how it ended.";
        for_leaders("merge", description, &properties, &[])
    }

    fn call(&self, tx: &mut Tx<'_>, caller: Caller, arguments: Value) -> Result<Attempted<String>> {
        let project = led_by(tx.connection(), caller)?.0.id;
        let (work, into) = match read(&arguments)? {
            Merged { task: Some(number), revision: None, into } => {
                (Work::Task(task_with_number(tx.connection(), project, number)?), into)
            }
            Merged { task: None, revision: Some(revision), into } => (Work::Own { revision }, into),
            Merged { .. } => {
                return Err(Error::invalid("task_or_revision", "Give either `task` or `revision`."));
            }
        };
        let merge = match merge_into(tx, caller, work, into.as_deref())? {
            Attempted::Done(merge) => merge,
            Attempted::NotAllowed(decision) => return Ok(Attempted::NotAllowed(decision)),
        };
        let problem = merge.problem.as_deref().unwrap_or_default();
        Ok(Attempted::Done(match merge.state {
            ProjectMergeState::Merged => format!("It is merged into {} already.", merge.line),
            ProjectMergeState::NotMerged => format!("Not merged into {}. {problem}", merge.line),
            ProjectMergeState::Waiting => {
                format!("It will be merged into {} after others, or once the user allows it.", merge.line)
            }
            ProjectMergeState::Merging => format!("It is being merged into {}.", merge.line),
            ProjectMergeState::Returning => format!("It goes back to its worker. {problem}"),
        }))
    }
}

struct RecordGrant;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Granted {
    action: Action,
    quote: String,
    #[serde(default)]
    gates: Vec<String>,
    #[serde(default)]
    once: bool,
}

impl Tool for RecordGrant {
    fn definition(&self) -> Definition {
        let actions = [Action::MergeMain, Action::MergeIntegration, Action::StartWorker].map(Action::as_str);
        let properties = json!({
            "action": { "enum": actions },
            "quote": text("The user's exact words to you that allow it"),
            "gates": {
                "type": "array", "items": { "type": "string" },
                "description": "Checks that must have passed each time",
            },
            "once": { "type": "boolean" },
        });
        let description = "Saves that the user allowed you something in this conversation, so that you don't \
                           have to ask each time. The user sees it and can take it back.";
        for_leaders("record_grant", description, &properties, &["action", "quote"])
    }

    fn call(&self, tx: &mut Tx<'_>, caller: Caller, arguments: Value) -> Result<Attempted<String>> {
        let (_, subject) = led_by(tx.connection(), caller)?;
        let Granted { action, quote, gates, once } = read(&arguments)?;
        let said = Some(quote.trim()).filter(|quote| !quote.is_empty());
        let message = match said {
            Some(words) => user_message(tx.connection(), subject.agent, words)?,
            None => None,
        };
        let message = message.ok_or_else(|| {
            Error::invalid("no_such_words", "The user never wrote exactly this to you. Copy their words.")
        })?;
        let sent_at = Timestamp::from_millisecond(message.sent_at_ms)
            .map_err(|error| Error::invalid("invalid_time", error.to_string()))?;
        let evidence = Evidence { message: message.id, author: Author::User, sent_to: subject, sent_at };
        record_grant(tx, subject, action, Terms { gates, once, expires_at_ms: None }, &evidence)?;
        Ok(Attempted::Done("Saved.".into()))
    }
}
