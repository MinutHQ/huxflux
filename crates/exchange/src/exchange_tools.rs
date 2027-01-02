//! What agents can do with other servers. The commands decide what is allowed, not these.

use std::time::Duration;

use async_trait::async_trait;
use futures_util::future::join_all;
use huxflux_agents::agent;
use huxflux_artifacts::{artifact_with_number, given_to};
use huxflux_kernel::{ArtifactId, Error, Result, ServerId};
use huxflux_policy::{Attempted, Caller, Subject};
use huxflux_store::{Store, Tx};
use huxflux_tools::{Definition, Role, Tool};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::time::timeout;

use crate::{
    commands::plan_push::plan_push,
    exchange_data_tool::ArtifactData,
    exchange_model::NewHome,
    exchange_remote::For,
    exchange_servers::{Exchange, plain},
    exchange_store as store,
};

pub(crate) const PUSH_ARTIFACT: &str = "push_artifact";
/// For all servers together, so that an agent isn't held up for long.
pub(crate) const PATIENCE: Duration = Duration::from_secs(15);
/// That are asked about at once.
const MOST: usize = 20;

pub fn tools(exchange: &Exchange) -> Vec<Box<dyn Tool>> {
    let data = with_homes(Box::new(ArtifactData(exchange.clone())), exchange);
    vec![Box::new(PushArtifact(exchange.clone())), data]
}

/// Lets a tool that reads artifacts first ask their homes whether agents may still have them.
pub fn with_homes(tool: Box<dyn Tool>, exchange: &Exchange) -> Box<dyn Tool> {
    Box::new(AsksHomes { tool, exchange: exchange.clone() })
}

struct PushArtifact(Exchange);

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Wanted {
    artifact: u32,
    to: Option<String>,
}

/// What the call gets, once the servers have been asked.
#[derive(Serialize, Deserialize)]
struct Found {
    artifact: ArtifactId,
    /// Where it can go, by the name that the agent uses.
    places: Vec<(String, ServerId, String)>,
    to: Option<String>,
}

fn agent_of(caller: Caller) -> Result<Subject> {
    match caller {
        Caller::Agent(subject) => Ok(subject),
        _ => Err(Error::denied("agents_only", "Only agents use this.")),
    }
}

#[async_trait]
impl Tool for PushArtifact {
    fn definition(&self) -> Definition {
        Definition {
            name: PUSH_ARTIFACT.into(),
            description: "Sends an artifact to another server, if the user agrees.".into(),
            input: json!({ "type": "object", "required": ["artifact"], "properties": {
                "artifact": { "type": "integer" },
                "to": { "type": "string", "description": "Leave out to see places, or for a next version" },
            }}),
            roles: Role::ALL.into(),
        }
    }

    async fn before_call(&self, db: &Store, caller: Caller, arguments: Value) -> Result<Value> {
        let wrong = |error: serde_json::Error| Error::invalid("invalid_arguments", error.to_string());
        let Wanted { artifact, to } = serde_json::from_value(arguments).map_err(wrong)?;
        let subject = agent_of(caller)?;
        let read = db.read(move |connection| {
            let artifact = artifact_with_number(connection, caller, artifact)?.id;
            let has_home = store::link(connection, artifact)?.is_some();
            let servers = if has_home { Vec::new() } else { store::servers(connection)? };
            Ok((artifact, servers, agent(connection, subject.agent)?.name))
        });
        let (artifact, servers, name) = read.await?;
        let who = For::Agent(name);
        let spaces = servers.iter().map(|server| timeout(PATIENCE, self.0.spaces(server.id, &who)));
        let mut places = Vec::new();
        for (server, found) in servers.iter().zip(join_all(spaces).await) {
            // One that can't be reached doesn't keep the agent from the others.
            for space in found.into_iter().flatten().flatten() {
                places.push((format!("{} / {}", server.name, plain(&space.name)), server.id, space.id));
            }
        }
        Ok(serde_json::to_value(Found { artifact, places, to })?)
    }

    fn call(&self, tx: &mut Tx<'_>, caller: Caller, arguments: Value) -> Result<Attempted<String>> {
        let Found { artifact, places, to } = serde_json::from_value(arguments)?;
        let has_home = store::link(tx.connection(), artifact)?.is_some();
        let to = match to {
            _ if has_home => None,
            Some(to) => {
                let mut fitting = places.iter().filter(|(name, ..)| *name == to);
                match (fitting.next(), fitting.next()) {
                    (Some((name, server, space)), None) => {
                        let space_name = name.clone();
                        Some(NewHome { server: *server, space: space.clone(), space_name })
                    }
                    (Some(_), Some(_)) => {
                        let text = "Several places have this name. Ask the user to push it.";
                        return Err(Error::conflict("place_unclear", text));
                    }
                    (None, _) => return Err(Error::not_found("place_not_found", listed(&places))),
                }
            }
            None => return Ok(Attempted::Done(listed(&places))),
        };
        Ok(match plan_push(tx, caller, artifact, to)? {
            Attempted::Done(_) => Attempted::Done("It is on its way. You will hear when it is there.".into()),
            Attempted::NotAllowed(decision) => Attempted::NotAllowed(decision),
        })
    }
}

fn listed(places: &[(String, ServerId, String)]) -> String {
    if places.is_empty() {
        return "There is no place that you can send it to at the moment.".into();
    }
    let names: Vec<_> = places.iter().map(|(name, ..)| name.as_str()).collect();
    format!("Say as `to` where it should go:\n{}", names.join("\n"))
}

struct AsksHomes {
    tool: Box<dyn Tool>,
    exchange: Exchange,
}

#[async_trait]
impl Tool for AsksHomes {
    fn definition(&self) -> Definition {
        self.tool.definition()
    }

    async fn before_call(&self, db: &Store, caller: Caller, arguments: Value) -> Result<Value> {
        if let Caller::Agent(subject) = caller {
            let number =
                arguments.get("artifact").and_then(Value::as_u64).and_then(|one| u32::try_from(one).ok());
            let read = db.read(move |connection| {
                let mut given = given_to(connection, subject)?;
                if let Some(number) = number {
                    let one = artifact_with_number(connection, Caller::User, number).map(|one| one.id).ok();
                    given.retain(|id| Some(*id) == one);
                }
                given.truncate(MOST);
                Ok(given)
            });
            // Only an answer changes something. Without one, what was known counts.
            let asks = read.await?.into_iter().map(|id| self.exchange.before_showing(id));
            timeout(PATIENCE, join_all(asks)).await.ok();
        }
        self.tool.before_call(db, caller, arguments).await
    }

    fn call(&self, tx: &mut Tx<'_>, caller: Caller, arguments: Value) -> Result<Attempted<String>> {
        self.tool.call(tx, caller, arguments)
    }
}
