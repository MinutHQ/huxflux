use huxflux_kernel::{Error, RequestId, Result};
use huxflux_store::{NewEvent, Tx};

use crate::{
    policy_model::{Answer, Caller, RequestState},
    policy_store,
};

/// Saves the user's answer. The agent uses it by trying the same thing again.
pub fn answer_request(tx: &mut Tx<'_>, caller: Caller, id: RequestId, answer: Answer) -> Result<()> {
    caller.require_user()?;
    let request = policy_store::request(tx.connection(), id)?
        .ok_or_else(|| Error::not_found("request_not_found", "There is no such question."))?;
    let state = match answer {
        Answer::Approve => RequestState::Approved,
        Answer::Decline => RequestState::Declined,
    };
    if request.state == state {
        return Ok(());
    }
    if request.state != RequestState::Waiting {
        return Err(Error::conflict("already_answered", "This question was already answered."));
    }
    policy_store::save_request_state(tx.connection(), id, state)?;
    tx.publish(NewEvent {
        topic: format!("agent:{}", request.agent),
        kind: "approval.answered",
        actor: Some(caller.name()),
        data: serde_json::json!({ "id": id, "answer": answer }),
    })
}
