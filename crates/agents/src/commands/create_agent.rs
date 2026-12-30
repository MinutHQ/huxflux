use huxflux_kernel::{AgentId, Error, Result, check_name};
use huxflux_policy::{Action, Attempt, Attempted, Caller, Decision, authorize, copy_levels};
use huxflux_store::{NewEvent, Tx};
use huxflux_tools::{Role, role, set_role};
use huxflux_workspaces::{NewWorkspace, create_workspace};

use crate::{
    agents_limits::check_room,
    agents_model::{AgentRecord, NewAgent, check_content},
    agents_names::{line_name, name_of},
    agents_naming::NameSource,
    agents_queries::naming,
    agents_store,
    commands::send_message::send_message,
};

/// Only the user and leaders start agents. One that is in a project belongs to it from the start.
pub fn create_agent(tx: &mut Tx<'_>, caller: Caller, new: NewAgent) -> Result<Attempted<AgentId>> {
    let project = match caller {
        Caller::User => new.project,
        Caller::Agent(subject) => {
            if role(tx.connection(), subject.agent)?.0 != Role::Leader {
                let text = "Only the leader of a project can start others.";
                return Err(Error::denied("leaders_only", text));
            }
            subject.project
        }
    };
    check_room(tx.connection(), project, None)?;
    let (name, name_source) = match (&new.name, &new.message) {
        (Some(name), _) => {
            let source = if caller == Caller::User { NameSource::User } else { NameSource::Task };
            (check_name(name)?.to_owned(), source)
        }
        (None, Some(message)) => {
            check_content(&message.text, message.files.len())?;
            name_of(&message.text, &message.files.iter().map(|file| file.name.as_str()).collect::<Vec<_>>())
        }
        (None, None) => return Err(Error::invalid("no_name", "Give the worker a message or a name.")),
    };
    if new.direct || !new.settings.is_empty() {
        caller.require_user()?;
    }
    let place = new.repository.map_or_else(|| "an empty folder".into(), |id| id.to_string());
    let attempt = Attempt {
        action: Action::StartWorker,
        target: format!("{} on {} in {place} from {:?}: {name}", new.harness, new.machine, new.base),
        summary: format!("Start the worker \"{name}\" with {}.", new.harness),
        passed_gates: Vec::new(),
    };
    match authorize(tx, caller, attempt)? {
        Decision::Allowed => {}
        decision => return Ok(Attempted::NotAllowed(decision)),
    }

    let id = AgentId::generate();
    let text = id.to_string();
    let short = text.get(text.len().saturating_sub(8)..).unwrap_or(&text);
    let has_line = new.repository.is_some() && !new.direct;
    let prefix = naming(tx.connection())?.line_prefix;
    let line = has_line.then(|| line_name(&prefix, &name, short));
    let workspace =
        NewWorkspace { repository: new.repository, line, base: new.base, project, direct: new.direct };
    let workspace = create_workspace(tx, new.machine, workspace)?;
    let agent = AgentRecord {
        id,
        name,
        name_source,
        harness: new.harness,
        machine: new.machine,
        workspace,
        started_by: match caller {
            Caller::User => None,
            Caller::Agent(subject) => Some(subject.agent),
        },
        session: None,
        settings: new.settings,
    };
    agents_store::add_agent(tx.connection(), &agent)?;
    tx.publish(NewEvent {
        topic: format!("agent:{id}"),
        kind: "agent.created",
        actor: Some(caller.name()),
        data: serde_json::json!({ "name": agent.name, "name_source": name_source, "started_by": agent.started_by }),
    })?;
    if project.is_some() {
        set_role(tx, id, Role::Worker, project)?;
    }
    if let Caller::Agent(subject) = caller {
        copy_levels(tx, subject.agent, id)?;
    }
    if let Some(message) = new.message {
        send_message(tx, caller, id, message)?;
    }
    Ok(Attempted::Done(id))
}
