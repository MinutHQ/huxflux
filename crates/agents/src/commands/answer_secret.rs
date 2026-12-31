use huxflux_kernel::{CredentialId, Error, RequestId, Result};
use huxflux_policy::Caller;
use huxflux_profiles::{GivenTo, create_credential, credential, give_credential, given_on};
use huxflux_sandboxes::{Kinds, check_credential, note_user};
use huxflux_store::{NewEvent, Tx};

use crate::{
    agents_model::{AgentRecord, agent_not_found},
    agents_queries::is_active,
    agents_secrets::{SecretAnswer, SecretFor, SecretRequest, SecretState, ready},
    agents_secrets_queries::place_of,
    agents_secrets_store, agents_store,
    commands::tell_agent::tell_agent,
};

/// The secret goes only into the credential. The agent hears that it is ready, and how to use it.
pub fn answer_secret(
    tx: &mut Tx<'_>,
    caller: Caller,
    kinds: &Kinds,
    id: RequestId,
    answer: SecretAnswer,
) -> Result<()> {
    caller.require_user()?;
    let request = agents_secrets_store::find(tx.connection(), id)?;
    if !request.state.is_open()
        || request.state == SecretState::Later && matches!(answer, SecretAnswer::Later)
    {
        return Err(Error::conflict("already_answered", "This was answered already."));
    }
    if !is_active(tx.connection(), request.agent)? {
        return Err(Error::conflict(
            "agent_gone",
            "This worker was removed, so it doesn't need this any more.",
        ));
    }
    let agent = agents_store::agent(tx.connection(), request.agent)?.ok_or_else(agent_not_found)?;
    let wanted = &request.wanted.suggested.name;
    let (state, given, text) = match answer {
        SecretAnswer::Refuse => {
            (SecretState::Refused, None, format!("The user won't give you this: {wanted}. Go on without it."))
        }
        SecretAnswer::Later => {
            let text = format!("The user will give you this later: {wanted}. Go on without it for now.");
            (SecretState::Later, None, text)
        }
        SecretAnswer::Give { credential, to } => {
            let id = create_credential(tx, caller, credential)?;
            (SecretState::Ready, Some(id), give(tx, caller, kinds, &request, &agent, (id, to))?)
        }
        SecretAnswer::Use { credential: id, to } => {
            if credential(tx.connection(), id)?.needs_secret {
                let text = "The secret of this credential was lost. Give it again first.";
                return Err(Error::conflict("needs_secret", text));
            }
            (SecretState::Ready, Some(id), give(tx, caller, kinds, &request, &agent, (id, to))?)
        }
    };
    agents_secrets_store::answer(tx.connection(), id, state, given)?;
    tx.publish(NewEvent {
        topic: format!("agent:{}", request.agent),
        kind: "secret.answered",
        actor: Some(caller.name()),
        data: serde_json::json!({ "id": id, "state": state }),
    })?;
    tell_agent(tx, request.agent, format!("secret:{id}"), text)?;
    note_user(tx, agent.machine)
}

/// Returns what the agent is told.
fn give(
    tx: &mut Tx<'_>,
    caller: Caller,
    kinds: &Kinds,
    request: &SecretRequest,
    agent: &AgentRecord,
    (id, to): (CredentialId, SecretFor),
) -> Result<String> {
    let place = place_of(tx.connection(), kinds, agent)?;
    let content = credential(tx.connection(), id)?.content;
    place.check(&content, to, request.project.is_some())?;
    let to = match (to, request.project) {
        (SecretFor::Everyone, _) => GivenTo::Everyone,
        (SecretFor::Sandbox, _) => GivenTo::Machine(agent.machine),
        (SecretFor::Project, Some(project)) => GivenTo::Project(project),
        (SecretFor::Worker | SecretFor::Project, _) => GivenTo::Agent(agent.id),
    };
    give_credential(tx, caller, id, to)?;
    // Otherwise the sandbox would go on without it, and nobody would know why.
    if let Some(used) = given_on(tx.connection(), agent.machine)?.iter().find(|used| used.id == id) {
        check_credential(tx.connection(), kinds, agent.machine, used)?;
    }
    Ok(ready(&content, &request.wanted.suggested.name, place))
}
