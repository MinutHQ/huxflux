use huxflux_kernel::{Error, Result, TurnId};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};
use serde_json::json;

use crate::{agents_reading_store, agents_store, agents_turn::TurnState, agents_usage::USAGE_LIMIT};

/// The user has seen that this turn failed, and leaves it like that. The next failure is another turn.
pub fn dismiss_failure(tx: &mut Tx<'_>, caller: Caller, id: TurnId) -> Result<()> {
    caller.require_user()?;
    let turn = agents_store::turn(tx.connection(), id)?
        .ok_or_else(|| Error::not_found("turn_not_found", "There is no such turn."))?;
    // At a usage limit, the user is asked something, and that needs an answer.
    let is_asked = turn.failure.as_ref().is_some_and(|failure| failure.code == USAGE_LIMIT);
    if turn.state != TurnState::Failed || is_asked {
        return Err(Error::conflict("not_a_failure", "Only a failure can be dismissed."));
    }
    if !agents_reading_store::dismiss(tx.connection(), id)? {
        return Ok(());
    }
    tx.publish(NewEvent {
        topic: format!("agent:{}", turn.agent),
        kind: "agent.failure_dismissed",
        actor: Some(caller.name()),
        data: json!({ "turn": id }),
    })
}
