//! How leaders start and direct their workers.

use huxflux_agents::{
    Delivery, NewAgent, NewMessage, Wanted, agent, check_reason, choice_for, choose_for_worker, create_agent,
    send_message, stop_agent,
};
use huxflux_kernel::{AgentId, Error, Result};
use huxflux_policy::{Attempted, Caller};
use huxflux_store::Tx;
use huxflux_tasks::{Assignee, NewWorker, assign_task, repository_named, task_with_number};
use huxflux_tools::{Definition, Tool};
use huxflux_workspaces::workspace;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    projects_flow::led_by,
    projects_merging::may_start,
    projects_tools::{for_leaders, read, text},
};

/// What to run on, and why. Nothing else about a worker can be set here.
fn wanted(
    (harness, account): (Option<String>, Option<String>),
    model: Option<String>,
    effort: Option<String>,
    reason: Option<&str>,
) -> Result<Option<(Wanted, String)>> {
    let wanted = Wanted { harness, account, model, effort };
    if wanted.is_empty() {
        return Ok(None);
    }
    Ok(Some((wanted, check_reason(reason.unwrap_or_default())?)))
}

pub(crate) struct StartWorker;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Started {
    task: Option<u32>,
    repository: Option<String>,
    name: Option<String>,
    message: Option<String>,
    harness: Option<String>,
    account: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    reason: Option<String>,
}

impl Tool for StartWorker {
    fn definition(&self) -> Definition {
        let properties = json!({
            "task": { "type": "integer", "description": "Number of the task it works on" },
            "repository": text("Name of the one to work in, if not your own or the task's"),
            "name": text("Without a task: a short name"),
            "message": text("Without a task: everything it needs to know"),
            "harness": text("What it runs on. `get_project` lists what there is."),
            "account": text("Name of one that `get_project` lists for this harness"),
            "model": { "type": "string" },
            "effort": { "type": "string" },
            "reason": text("Why you choose these, in one short sentence"),
        });
        let description = "Starts a worker with a workspace of its own, on a task or with a message. You are \
                           told when it has finished, so never wait for it.";
        for_leaders("start_worker", description, &properties, &[])
    }

    fn call(&self, tx: &mut Tx<'_>, caller: Caller, arguments: Value) -> Result<Attempted<String>> {
        let (project, subject) = led_by(tx.connection(), caller)?;
        let own = agent(tx.connection(), subject.agent)?;
        let machine = own.machine;
        let Started { task: number, repository, name, message, harness, account, model, effort, reason } =
            read(&arguments)?;
        let named = |name: &str| repository_named(tx.connection(), name);
        let repository = repository.as_deref().map(named).transpose()?;
        let wanted = wanted((harness, account), model, effort, reason.as_deref())?;
        let asked = wanted.as_ref().map(|(wanted, _)| wanted.clone()).unwrap_or_default();
        let choice = choice_for(tx.connection(), subject.agent, asked)?;
        let (harness, account, settings) = (choice.harness.clone(), choice.account, choice.settings());
        let started = match (number, name, message) {
            (Some(number), None, None) => {
                let id = task_with_number(tx.connection(), project.id, number)?;
                let base = None;
                let access = None;
                let new = NewWorker { harness, account, machine, repository, base, settings, access };
                assign_task(tx, caller, id, Assignee::New(new), may_start)?
            }
            (None, name, Some(text)) => {
                let place = workspace(tx.connection(), own.workspace)?.and_then(|place| place.repository);
                let new = NewAgent {
                    name,
                    message: Some(NewMessage { text, ..NewMessage::default() }),
                    harness,
                    account,
                    machine,
                    repository: repository.or(place),
                    base: None,
                    project: Some(project.id),
                    direct: false,
                    access: None,
                    settings,
                };
                create_agent(tx, caller, new)?
            }
            _ => {
                return Err(Error::invalid("task_or_message", "Give either `task` or `message`."));
            }
        };
        Ok(match started {
            Attempted::Done(id) => {
                if let Some((wanted, reason)) = wanted {
                    choose_for_worker(tx, caller, id, wanted, &reason)?;
                }
                Attempted::Done(format!("Started {id}."))
            }
            Attempted::NotAllowed(decision) => Attempted::NotAllowed(decision),
        })
    }
}

pub(crate) struct MessageWorker;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Said {
    worker: AgentId,
    message: String,
    harness: Option<String>,
    account: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    reason: Option<String>,
}

impl Tool for MessageWorker {
    fn definition(&self) -> Definition {
        let properties = json!({
            "worker": text("Its ID"),
            "message": { "type": "string" },
            "harness": text("To change what it runs on from its next turn, such as after failed checks"),
            "account": text("Name of one that `get_project` lists for this harness"),
            "model": { "type": "string" },
            "effort": { "type": "string" },
            "reason": text("Why you change it"),
        });
        let description = "Writes to a worker, also while it works. You are told when it has answered.";
        for_leaders("message_worker", description, &properties, &["worker", "message"])
    }

    fn call(&self, tx: &mut Tx<'_>, caller: Caller, arguments: Value) -> Result<Attempted<String>> {
        led_by(tx.connection(), caller)?;
        let Said { worker, message: text, harness, account, model, effort, reason } = read(&arguments)?;
        if let Some((wanted, reason)) = wanted((harness, account), model, effort, reason.as_deref())? {
            choose_for_worker(tx, caller, worker, wanted, &reason)?;
        }
        let new = NewMessage { text, delivery: Delivery::ThisTurn, ..NewMessage::default() };
        send_message(tx, caller, worker, new)?;
        Ok(Attempted::Done("Sent.".into()))
    }
}

pub(crate) struct StopWorker;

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
