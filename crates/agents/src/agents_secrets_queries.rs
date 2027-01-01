use huxflux_kernel::{AgentId, Result};
use huxflux_protocol::Isolation;
use huxflux_sandboxes::{Kinds, hides_credentials, is_sandbox};
use rusqlite::Connection;
use serde::Serialize;
use utoipa::ToSchema;

use crate::{
    agents_access::reach,
    agents_model::{AgentRecord, agent_not_found},
    agents_queries::is_active,
    agents_secrets::{Place, SecretFor, SecretRequest, SecretState, choices_on},
    agents_secrets_store, agents_store,
};

/// A request, with what the user can choose.
#[derive(Clone, Debug, Serialize, ToSchema)]
pub(crate) struct OpenSecretRequest {
    #[serde(flatten)]
    request: SecretRequest,
    /// Whether it can be added from outside, so that the worker never sees it. Otherwise only `sent_as` a variable works.
    can_hide: bool,
    /// Who can get it. The first is the narrowest.
    may_be_for: Vec<SecretFor>,
    /// What that means, for people. One sentence each.
    meaning: Vec<String>,
}

/// Those that the user can still answer, also after "later".
pub(crate) fn open_requests(connection: &Connection, kinds: &Kinds) -> Result<Vec<OpenSecretRequest>> {
    let mut open = Vec::new();
    for request in agents_secrets_store::open(connection)? {
        if !is_active(connection, request.agent)? {
            continue;
        }
        let agent = agents_store::agent(connection, request.agent)?.ok_or_else(agent_not_found)?;
        let place = place_of(connection, kinds, &agent)?;
        open.push(OpenSecretRequest {
            can_hide: place.can_hide(),
            may_be_for: place.choices(request.project.is_some()),
            meaning: place.meaning(),
            request,
        });
    }
    Ok(open)
}

/// What agents ask for and can't go on without.
pub fn waiting_secrets(connection: &Connection) -> Result<Vec<SecretRequest>> {
    let mut waiting = agents_secrets_store::open(connection)?;
    waiting.retain(|one| one.state == SecretState::Waiting);
    let mut active = Vec::new();
    for one in waiting {
        if is_active(connection, one.agent)? {
            active.push(one);
        }
    }
    Ok(active)
}

/// Who can get what this agent asks for. The first is the narrowest.
pub fn secret_choices(connection: &Connection, request: &SecretRequest) -> Result<Vec<SecretFor>> {
    let agent = agents_store::agent(connection, request.agent)?.ok_or_else(agent_not_found)?;
    Ok(choices_on(is_sandbox(connection, agent.machine)?, request.project.is_some()))
}

pub fn waits_for_secret(connection: &Connection, agent: AgentId) -> Result<bool> {
    let all = agents_secrets_store::of_agent(connection, agent)?;
    Ok(all.iter().any(|one| one.state == SecretState::Waiting))
}

pub(crate) fn place_of(connection: &Connection, kinds: &Kinds, agent: &AgentRecord) -> Result<Place> {
    if let Some(can_hide) = hides_credentials(connection, kinds, agent.machine)? {
        return Ok(Place::Sandbox { can_hide });
    }
    let is_free = reach(connection, agent.id)?.isolation == Isolation::AsYou;
    Ok(if is_free { Place::Free } else { Place::Restricted })
}
