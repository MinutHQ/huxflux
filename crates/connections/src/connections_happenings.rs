//! What happens in the rest of the hub to the work of outside agents, and what they hear of it.

use huxflux_access::rights;
use huxflux_agents::{agent, said_in, work_for};
use huxflux_artifacts::artifact;
use huxflux_kernel::{
    AgentId, ArtifactId, ConnectionId, ErrorKind, OutsideRequestId, PullId, Result, TurnId,
};
use huxflux_policy::Caller;
use huxflux_protocol::Event;
use huxflux_pulls::{PullDetails, pull};
use huxflux_store::Tx;
use rusqlite::Connection;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

use crate::{
    connections_pulls_model::Known, connections_pulls_store as pulls, connections_store,
    connections_tell::tell,
};

const LINKED: &str = "pull.linked";
const PULL_CHANGED: &str = "pull.changed";
const MADE: &str = "artifact.created";
const NEW_VERSION: &str = "artifact.versioned";
const COMMENTED: &str = "artifact.commented";

/// These also count when the work has ended.
pub(crate) fn is_late(kind: &str) -> bool {
    [LINKED, PULL_CHANGED, MADE, NEW_VERSION, COMMENTED].contains(&kind)
}

pub(crate) fn pass_on(tx: &mut Tx<'_>, event: &Event) -> Result<()> {
    match event.kind.as_str() {
        "turn.changed" => of_turn(tx, event),
        LINKED | PULL_CHANGED => of_pull(tx, event),
        MADE | NEW_VERSION => {
            let version = event.data.get("version").cloned();
            of_artifact(tx, event, "artifact.published", ("version", version))
        }
        COMMENTED => {
            let comment = event.data.get("id").cloned();
            of_artifact(tx, event, "artifact.commented", ("comment", comment))
        }
        _ => Ok(()),
    }
}

/// What the event is about, such as `agent:…`.
fn subject<T: std::str::FromStr>(event: &Event) -> Option<T> {
    event.topic.split_once(':')?.1.parse().ok()
}

fn field<T: DeserializeOwned>(event: &Event, name: &str) -> Option<T> {
    serde_json::from_value(event.data.get(name)?.clone()).ok()
}

/// What is gone by now is no news, and what this connection may not see seems to be gone.
fn if_there<T>(found: Result<T>) -> Result<Option<T>> {
    match found {
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::Denied) => Ok(None),
        found => found.map(Some),
    }
}

/// Whose work this agent does, and its newest request.
fn owner(connection: &Connection, id: AgentId) -> Result<Option<(ConnectionId, OutsideRequestId)>> {
    let Some(agent) = if_there(agent(connection, id))? else { return Ok(None) };
    let Some(owner) = agent.connection else { return Ok(None) };
    if if_there(rights(connection, owner))?.is_none() {
        return Ok(None);
    }
    let request = connections_store::newest_for(connection, owner, id, agent.project)?;
    Ok(request.map(|request| (owner, request)))
}

/// A message counts once its text is complete, which is at the end of the turn.
fn of_turn(tx: &mut Tx<'_>, event: &Event) -> Result<()> {
    if event.data.get("state") != Some(&json!("finished")) {
        return Ok(());
    }
    let (Some(id), Some(turn)) = (subject::<AgentId>(event), field::<TurnId>(event, "id")) else {
        return Ok(());
    };
    let connection = tx.connection();
    let Some((owner, _)) = owner(connection, id)? else { return Ok(()) };
    let Some(request) = asked_for(connection, owner, id, turn)? else { return Ok(()) };
    if said_in(connection, turn)?.is_none() {
        return Ok(());
    }
    tell(tx, owner, "message.sent", json!({ "request": request }))
}

/// The request that a turn worked on. An agent can have had several, one after the other.
fn asked_for(
    connection: &Connection,
    owner: ConnectionId,
    agent: AgentId,
    turn: TurnId,
) -> Result<Option<OutsideRequestId>> {
    for request in connections_store::newest_of(connection, owner, agent)? {
        let is_it = match request.message {
            Some(message) => work_for(connection, message)?.turn == Some(turn),
            None => true,
        };
        if is_it {
            return Ok(Some(request.id));
        }
    }
    Ok(None)
}

fn of_pull(tx: &mut Tx<'_>, event: &Event) -> Result<()> {
    let Some(id) = subject::<PullId>(event) else { return Ok(()) };
    let Some(now) = if_there(pull(tx.connection(), id))? else { return Ok(()) };
    let mut told = Vec::new();
    for link in &now.pull.links {
        // Several agents of one connection can work on it.
        if let Some((owner, request)) = owner(tx.connection(), link.agent)?
            && !told.contains(&owner)
        {
            told.push(owner);
            tell_of_pull(tx, owner, request, &now, event.kind == LINKED)?;
        }
    }
    Ok(())
}

fn tell_of_pull(
    tx: &mut Tx<'_>,
    owner: ConnectionId,
    request: OutsideRequestId,
    now: &PullDetails,
    is_linked: bool,
) -> Result<()> {
    let id = now.pull.id;
    let known = pulls::known(tx.connection(), owner, id)?;
    let next = known.as_ref().unwrap_or(&Known::NEW).updated(now);
    let mut news = Vec::new();
    match &known {
        Some(known) => news = known.news(&next),
        None if is_linked => {
            news.push("pull_request.opened");
            news.extend(Known::NEW.news(&next));
        }
        // From before the hub kept track, so nobody knows what is new.
        None => {}
    }
    if known.as_ref() != Some(&next) {
        pulls::save(tx.connection(), owner, id, &next)?;
    }
    let url = now.pull.summary.as_ref().map(|summary| &summary.url);
    for kind in news {
        tell(tx, owner, kind, json!({ "request": request, "url": url }))?;
    }
    Ok(())
}

fn of_artifact(
    tx: &mut Tx<'_>,
    event: &Event,
    kind: &'static str,
    (name, value): (&str, Option<Value>),
) -> Result<()> {
    let Some(id) = subject::<ArtifactId>(event) else { return Ok(()) };
    let Some(found) = if_there(artifact(tx.connection(), Caller::User, id))? else { return Ok(()) };
    let Some(maker) = found.artifact.agent else { return Ok(()) };
    let Some((owner, request)) = owner(tx.connection(), maker)? else { return Ok(()) };
    let seen = if_there(artifact(tx.connection(), Caller::Outside(owner), id))?;
    // One that came from another home isn't theirs to know.
    let is_about = |number| event.data.get("version").and_then(Value::as_u64) == Some(u64::from(number));
    if !seen.is_some_and(|seen| seen.versions.iter().any(|version| is_about(version.number))) {
        return Ok(());
    }
    tell(tx, owner, kind, json!({ "request": request, "artifact": id, name: value }))
}
