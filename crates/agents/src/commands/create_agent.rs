use huxflux_access::rights;
use huxflux_kernel::{AgentId, Error, ProjectId, Result, check_name};
use huxflux_machines::{check_access, harness_title};
use huxflux_policy::{Action, Attempt, Attempted, Caller, Decision, Subject, authorize, copy_levels};
use huxflux_profiles::{access_of, give_access, limits_of};
use huxflux_sandboxes::check_fits;
use huxflux_store::{NewEvent, Tx};
use huxflux_tools::{Role, role, set_role};
use huxflux_workspaces::{NewWorkspace, create_workspace};

use crate::{
    agents_access::check_within,
    agents_accounts::account_for,
    agents_choices::{Choice, category_of},
    agents_commands::{as_words, expected, is_command},
    agents_commands_store as commands_store,
    agents_connections::{check_new, works_for},
    agents_defaults::complete,
    agents_events::AgentEvent,
    agents_harness_store::offered_to_others,
    agents_limits::check_room,
    agents_model::{AgentRecord, NewAgent, check_content},
    agents_names::{line_name, name_of},
    agents_naming::NameSource,
    agents_offers::Place,
    agents_queries::naming,
    agents_seat::Seat,
    agents_store,
    commands::send_message::send_message,
};

/// The user, leaders and outside agents start agents. One that is in a project belongs to it from the start.
pub fn create_agent(tx: &mut Tx<'_>, caller: Caller, mut new: NewAgent) -> Result<Attempted<AgentId>> {
    let project = match caller {
        Caller::User | Caller::Outside(_) => new.project,
        Caller::Agent(subject) => {
            if role(tx.connection(), subject.agent)?.0 != Role::Leader {
                let text = "Only the leader of a project can start others.";
                return Err(Error::denied("leaders_only", text));
            }
            subject.project
        }
    };
    if new.harness.is_empty() {
        complete(tx.connection(), caller, &mut new)?;
    }
    let connection = works_for(tx.connection(), caller)?;
    if let Some(id) = connection {
        check_new(tx.connection(), id, caller, &new)?;
    }
    if let Caller::Outside(id) = caller {
        new.access = Some(rights(tx.connection(), id)?.access);
    }
    check_room(tx.connection(), project, None)?;
    let (name, name_source) = first_name(tx, caller, &new)?;
    let account = account_for(tx, caller, project, &new)?;
    new.account = Some(account);
    if caller != Caller::User {
        check_start(tx, caller, project, &new)?;
    }
    let place = new.repository.map_or_else(|| "an empty folder".into(), |id| id.to_string());
    let chosen: Vec<_> = new.settings.values().map(|value| format!(" {value}")).collect();
    let chosen = chosen.concat();
    let title = harness_title(tx.connection(), &new.harness)?;
    let attempt = Attempt {
        action: Action::StartWorker,
        target: format!("{}{chosen} on {} in {place} from {:?}: {name}", new.harness, new.machine, new.base),
        summary: format!("Start the worker \"{name}\" with {title}{chosen}."),
        passed_gates: Vec::new(),
    };
    match authorize(tx, caller, attempt)? {
        Decision::Allowed => {}
        decision => return Ok(Attempted::NotAllowed(decision)),
    }

    let id = AgentId::generate();
    let has_line = new.repository.is_some() && !new.direct;
    let line = has_line.then(|| own_line(tx, id, &name)).transpose()?;
    let NewAgent { repository, base, direct, .. } = new;
    let workspace = NewWorkspace { repository, line, base, project, direct, copy: None };
    let workspace = create_workspace(tx, new.machine, workspace)?;
    let agent = AgentRecord {
        id,
        name,
        name_source,
        harness: new.harness,
        account,
        machine: new.machine,
        workspace,
        started_by: match caller {
            Caller::User | Caller::Outside(_) => None,
            Caller::Agent(subject) => Some(subject.agent),
        },
        connection,
        settings: new.settings,
        chosen_because: None,
    };
    add(tx, caller, &agent, project, None)?;
    if let Caller::Agent(subject) = caller {
        copy_levels(tx, subject.agent, id)?;
    }
    let subject = Subject { agent: id, project };
    give_access(tx, caller, subject, new.access)?;
    let access = access_of(tx.connection(), subject)?;
    check_access(tx.connection(), new.machine, access.runs_in, access.level)?;
    check_fits(tx.connection(), new.machine, &limits_of(tx.connection(), subject)?)?;
    if let Caller::Agent(leader) = caller {
        check_within(tx.connection(), leader, subject)?;
    }
    if let Some(message) = new.message {
        send_message(tx, caller, id, message)?;
    }
    Ok(Attempted::Done(id))
}

/// The one that was given, or one from the message.
fn first_name(tx: &Tx<'_>, caller: Caller, new: &NewAgent) -> Result<(String, NameSource)> {
    if let Some(name) = &new.name {
        let is_from_agent = matches!(caller, Caller::Agent(_));
        let source = if is_from_agent { NameSource::Task } else { NameSource::User };
        return Ok((check_name(name)?.to_owned(), source));
    }
    let message = new
        .message
        .as_ref()
        .ok_or_else(|| Error::invalid("no_name", "Give the worker a message or a name."))?;
    check_content(&message.text, message.files.len())?;
    let place =
        commands_store::Place { machine: new.machine, harness: &new.harness, repository: new.repository };
    let is_command = is_command(caller, message, || expected(tx.connection(), place))?;
    let text = if is_command { as_words(&message.text) } else { message.text.as_str().into() };
    let files: Vec<_> = message.files.iter().map(|file| file.name.as_str()).collect();
    Ok(name_of(&text, &files))
}

/// Leaders and outside agents choose a harness, model and effort within what the user allows, and nothing else.
fn check_start(tx: &Tx<'_>, caller: Caller, project: Option<ProjectId>, new: &NewAgent) -> Result<()> {
    let offered = offered_to_others(tx.connection(), new.machine, &new.harness)?;
    if new.direct || new.settings.keys().any(|name| category_of(offered.as_ref(), name).is_none()) {
        caller.require_user()?;
    }
    let choice = Choice { account: new.account, ..Choice::of(&new.harness, &new.settings, offered.as_ref()) };
    // It was checked already, or is the default, which nobody has to allow.
    let kept = new.account.map(|account| Seat { harness: new.harness.clone(), account });
    Place::new(tx, (new.machine, project), &[], kept)?.check(&choice, true)
}

/// What its branch is called at first.
pub(crate) fn own_line(tx: &Tx<'_>, id: AgentId, name: &str) -> Result<String> {
    let text = id.to_string();
    let short = text.get(text.len().saturating_sub(8)..).unwrap_or(&text);
    Ok(line_name(&naming(tx.connection())?.line_prefix, name, short))
}

/// In a project, it begins as a worker.
pub(crate) fn add(
    tx: &mut Tx<'_>,
    caller: Caller,
    agent: &AgentRecord,
    project: Option<ProjectId>,
    copy_of: Option<AgentId>,
) -> Result<()> {
    agents_store::add_agent(tx.connection(), tx.now().as_millisecond(), agent)?;
    let AgentRecord { name, name_source, started_by, connection, .. } = agent;
    tx.publish(NewEvent::new(
        format!("agent:{}", agent.id),
        Some(caller.name()),
        &AgentEvent::Created {
            name: name.clone(),
            name_source: *name_source,
            started_by: *started_by,
            connection: *connection,
            copy_of,
        },
    )?)?;
    if project.is_some() {
        set_role(tx, agent.id, Role::Worker, project)?;
    }
    Ok(())
}
