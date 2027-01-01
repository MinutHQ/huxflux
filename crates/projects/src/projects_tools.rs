//! What leaders can do with their project. The commands decide what is allowed, not these.

use std::fmt::Write as _;

use huxflux_agents::{agent, is_active, offers, settings, user_message};
use huxflux_kernel::{AgentId, Error, Result};
use huxflux_policy::{Action, Attempted, Author, Caller, Evidence, Terms, record_grant};
use huxflux_store::Tx;
use huxflux_tasks::{Gate, task, task_of, task_with_number};
use huxflux_tools::{Definition, Role, Tool};
use jiff::Timestamp;
use rusqlite::Connection;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    commands::{
        merge_into::{Work, merge_into},
        start_project::start_project,
    },
    projects_flow::{advice, led_by},
    projects_model::{ProjectMergeState, ProjectState, limits},
    projects_proposal::Proposal,
    projects_queries::project,
    projects_worker_tools::{MessageWorker, StartWorker, StopWorker},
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

pub(crate) fn read<'a, T: Deserialize<'a>>(arguments: &'a Value) -> Result<T> {
    T::deserialize(arguments).map_err(|error| Error::invalid("invalid_arguments", error.to_string()))
}

pub(crate) fn text(description: &str) -> Value {
    json!({ "type": "string", "description": description })
}

pub(crate) fn for_leaders(
    name: &str,
    description: &str,
    properties: &Value,
    required: &[&str],
) -> Definition {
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
                "uses": {
                    "type": "array",
                    "description": "What workers should run on, if it matters",
                    "items": { "type": "object", "properties": {
                        "harness": { "type": "string" },
                        "model": { "type": "string" },
                        "effort": { "type": "string" },
                        "reason": { "type": "string" },
                    }, "required": ["harness", "reason"] },
                },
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Shown {
    #[serde(default)]
    choices: bool,
}

impl Tool for GetProject {
    fn definition(&self) -> Definition {
        let properties = json!({ "choices": {
            "type": "boolean", "description": "Also list the harnesses, accounts, models and efforts for workers",
        } });
        for_leaders("get_project", "Shows your project: limits, workers and merges.", &properties, &[])
    }

    fn call(&self, tx: &mut Tx<'_>, caller: Caller, arguments: Value) -> Result<Attempted<String>> {
        let (project, subject) = led_by(tx.connection(), caller)?;
        let mut text = described(tx.connection(), project.id)?;
        if read::<Shown>(&arguments)?.choices {
            let offers = offers(tx, subject.agent)?;
            write!(text, "\nWorkers can run on:\n{offers}{}", advice(tx, project.id)?).ok();
        }
        Ok(Attempted::Done(text))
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
        Gate::Artifact(gate) => gate.name.as_str(),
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
    let chosen = settings(connection, id)?.chosen;
    let chosen: Vec<_> = chosen.values().filter_map(Value::as_str).collect();
    let runs_on = [&[known.harness.as_str()], chosen.as_slice()].concat().join(" ");
    Ok(format!("{id} \"{}\" ({runs_on}): {}{own}", known.name, activity.as_str().unwrap_or_default()))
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
