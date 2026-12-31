use huxflux_kernel::{Error, RequestId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    agents_secrets::{Asked, SecretRequest, SecretState},
    agents_secrets_store,
};

/// More would only bury the user.
const MOST_WAITING: usize = 5;

/// The user is asked, and `answer_secret` tells the agent. Asking for the same again changes nothing.
pub(crate) fn ask_for_secret(tx: &mut Tx<'_>, caller: Caller, asked: Asked) -> Result<RequestId> {
    let Caller::Agent(subject) = caller else {
        return Err(Error::denied("agents_only", "Only an agent asks for this."));
    };
    let wanted = asked.checked()?;
    let earlier = agents_secrets_store::of_agent(tx.connection(), subject.agent)?;
    let is_same = |one: &&SecretRequest| {
        let (old, new) = (&one.wanted.suggested, &wanted.suggested);
        old.hosts == new.hosts && old.sent_as == new.sent_as
    };
    // The newest counts, because the user can have taken back an earlier one.
    match earlier.iter().rev().find(is_same) {
        Some(one) if one.state == SecretState::Waiting => return Ok(one.id),
        Some(one) if one.state == SecretState::Refused => {
            return Err(Error::denied("secret_refused", "The user said no to this. Go on without it."));
        }
        _ => {}
    }
    if earlier.iter().filter(|one| one.state == SecretState::Waiting).count() >= MOST_WAITING {
        let text = "The user hasn't answered your earlier requests yet. Wait for that.";
        return Err(Error::conflict("too_many_requests", text));
    }
    let request = SecretRequest {
        id: RequestId::generate(),
        agent: subject.agent,
        project: subject.project,
        state: SecretState::Waiting,
        wanted,
        asked_at_ms: tx.now().as_millisecond(),
    };
    agents_secrets_store::add(tx.connection(), &request)?;
    tx.publish(NewEvent {
        topic: format!("agent:{}", request.agent),
        kind: "secret.asked",
        actor: Some(caller.name()),
        data: serde_json::json!({ "id": request.id }),
    })?;
    Ok(request.id)
}
