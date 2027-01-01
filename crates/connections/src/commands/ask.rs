use std::collections::{BTreeMap, BTreeSet};

use huxflux_access::rights;
use huxflux_agents::{NewAgent, NewMessage, agent, create_agent, send_message, tags_of_bot};
use huxflux_kernel::{AgentId, ConnectionId, EntryId, Error, OutsideRequestId, ProjectId, Result, TaskId};
use huxflux_policy::{Attempted, Caller};
use huxflux_projects::{NewLeader, NewProject, ProjectLeader, create_project, may_start, project};
use huxflux_store::Tx;
use huxflux_tasks::{Assignee, NewTask, NewWorker, assign_task, create_task};

use crate::{
    connections_model::{Kind, MOST_OPEN, NewRequest, Request, State, Told, check_key},
    connections_places::{Choices, Place},
    connections_queries::now,
    connections_store,
};

/// Starts work for an outside agent, through the same commands as everyone else's. With a key that was used
/// before, returns the request that it made then.
pub fn ask(
    tx: &mut Tx<'_>,
    me: ConnectionId,
    new: &NewRequest,
    key: Option<&str>,
) -> Result<OutsideRequestId> {
    let rights = rights(tx.connection(), me)?;
    new.check()?;
    let fingerprint = new.fingerprint()?;
    if let Some(key) = key {
        check_key(key)?;
        if let Some((known, request)) = connections_store::with_key(tx.connection(), me, key)? {
            return if known == fingerprint { Ok(request) } else { Err(key_reused()) };
        }
    }
    if connections_store::open(tx.connection(), Some(me))?.len() >= MOST_OPEN {
        let text = format!("You have {MOST_OPEN} open requests. Wait until one has ended, or stop one.");
        return Err(Error::conflict("too_many_requests", text));
    }
    let caller = Caller::Outside(me);
    let place = |tx: &Tx<'_>| Choices::read(tx.connection(), &rights)?.place(new, &rights);
    let started = match new.kind {
        Kind::Message => {
            let agent = new
                .to
                .filter(|to| connections_store::knows(tx.connection(), me, &to.to_string()).unwrap_or(false));
            let agent = agent.ok_or_else(|| {
                Error::not_found("conversation_not_found", "You have no such conversation.")
            })?;
            let more = NewMessage { tags: tags_of_bot(&new.text), ..said(&new.text) };
            Started { message: Some(send_message(tx, caller, agent, more)?), ..Started::by(agent) }
        }
        Kind::Worker => {
            let place = place(tx)?;
            let agent = done(create_agent(tx, caller, worker(place, new.title.clone(), &new.text))?)?;
            // Written with it, in this same transaction.
            let sent = huxflux_agents::waiting_messages(tx.connection(), agent)?.pop().map(|one| one.id);
            Started { message: sent, ..Started::by(agent) }
        }
        Kind::Task => {
            let place = place(tx)?;
            start_task(tx, caller, new, place)?
        }
        Kind::Project => {
            let place = place(tx)?;
            start_project(tx, caller, new, place)?
        }
    };
    let request = save(tx, me, new, &started)?;
    if let Some(key) = key {
        connections_store::save_key(tx.connection(), me, key, &fingerprint, request)?;
    }
    Ok(request)
}

fn key_reused() -> Error {
    Error::conflict("key_reused", "Something else was sent with this key.")
}

struct Started {
    agent: AgentId,
    message: Option<EntryId>,
    task: Option<TaskId>,
    project: Option<ProjectId>,
}

impl Started {
    fn by(agent: AgentId) -> Self {
        Self { agent, message: None, task: None, project: None }
    }
}

fn save(tx: &mut Tx<'_>, me: ConnectionId, new: &NewRequest, started: &Started) -> Result<OutsideRequestId> {
    let now_ms = tx.now().as_millisecond();
    let title = agent(tx.connection(), started.agent)?.name;
    let request = Request {
        id: OutsideRequestId::generate(),
        connection: me,
        kind: new.kind,
        title,
        agent: started.agent,
        message: started.message,
        task: started.task,
        project: started.project,
        state: State::Working,
        told: Told::default(),
        created_at_ms: now_ms,
        changed_at_ms: now_ms,
    };
    let id = request.id;
    // What the answer to this call says already isn't news.
    let told = now(tx.connection(), request.clone())?.told;
    connections_store::save(tx.connection(), &Request { told, ..request })?;
    Ok(id)
}

fn done<T>(attempted: Attempted<T>) -> Result<T> {
    match attempted {
        Attempted::Done(value) => Ok(value),
        Attempted::NotAllowed(_) => Err(Error::denied("not_allowed", "The user doesn't allow this.")),
    }
}

fn said(text: &str) -> NewMessage {
    NewMessage { text: text.into(), ..NewMessage::default() }
}

fn worker(place: Place, name: Option<String>, text: &str) -> NewAgent {
    NewAgent {
        name,
        message: Some(said(text)),
        harness: place.harness,
        account: None,
        machine: place.machine,
        repository: place.repository,
        base: None,
        project: None,
        direct: false,
        access: None,
        settings: BTreeMap::new(),
    }
}

fn title_of(new: &NewRequest) -> String {
    const MOST: usize = 80;
    let line = new.text.lines().find(|line| !line.trim().is_empty()).unwrap_or_default().trim();
    new.title.clone().unwrap_or_else(|| line.chars().take(MOST).collect())
}

fn start_task(tx: &mut Tx<'_>, caller: Caller, new: &NewRequest, place: Place) -> Result<Started> {
    let task = NewTask {
        link: None,
        title: title_of(new),
        text: new.text.clone(),
        project: None,
        repository: place.repository,
        choose_repository: false,
        depends_on: BTreeSet::new(),
        gates: Vec::new(),
    };
    let task = create_task(tx, caller, task)?;
    let worker = NewWorker {
        harness: place.harness,
        account: None,
        machine: place.machine,
        repository: None,
        base: None,
        settings: BTreeMap::new(),
        access: None,
    };
    let agent = done(assign_task(tx, caller, task, Assignee::New(worker), may_start)?)?;
    Ok(Started { task: Some(task), ..Started::by(agent) })
}

fn start_project(tx: &mut Tx<'_>, caller: Caller, new: &NewRequest, place: Place) -> Result<Started> {
    let leader = NewLeader {
        harness: place.harness,
        account: None,
        machine: place.machine,
        repository: place.repository,
        base: None,
        settings: BTreeMap::new(),
    };
    let wanted = NewProject {
        link: None,
        name: title_of(new),
        goal: new.text.clone(),
        leader: ProjectLeader::New(leader),
        workers: new.workers,
        tokens: new.tokens,
        preset: None,
        access: None,
        gates: Vec::new(),
        choices: huxflux_agents::Choices::default(),
    };
    let id = create_project(tx, caller, wanted)?;
    let leader = project(tx.connection(), id)?.leader;
    Ok(Started { project: Some(id), ..Started::by(leader) })
}
