use huxflux_kernel::{EntryId, Error, Result, TurnId};
use huxflux_protocol::Failure;
use rusqlite::Connection;

use crate::{
    agents_model::MessageState, agents_naming_store::reply_in, agents_store, agents_tags::is_for_worker,
    agents_turn::TurnState, agents_usage::USAGE_LIMIT, agents_usage_store,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorkState {
    /// For an earlier turn, the workspace or the machine.
    Waiting,
    Working,
    /// It continues once the limit has reset or the user chooses something else.
    AtLimit,
    Finished,
    Failed,
    /// Also a message that was taken back.
    Stopped,
}

/// What came of one message.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Work {
    pub state: WorkState,
    pub turn: Option<TurnId>,
    pub failure: Option<Failure>,
    /// The last thing that the agent said in this turn.
    pub reply: Option<String>,
}

/// Follows a message through the turn that it became a part of, also when a usage limit split that in two.
pub fn work_for(connection: &Connection, message: EntryId) -> Result<Work> {
    let missing = || Error::not_found("message_not_found", "There is no such message.");
    let message = agents_store::message(connection, message)?.ok_or_else(missing)?;
    let none = |state| Work { state, turn: None, failure: None, reply: None };
    if message.state == MessageState::Cancelled {
        return Ok(none(WorkState::Stopped));
    }
    if !is_for_worker(&message.tags) {
        return Ok(none(WorkState::Finished));
    }
    let turn = message.turn.map(|turn| agents_store::turn(connection, turn)).transpose()?.flatten();
    let Some(mut turn) = turn else { return Ok(none(WorkState::Waiting)) };
    let state = loop {
        break match turn.state {
            TurnState::Queued => WorkState::Waiting,
            TurnState::Starting | TurnState::Working | TurnState::WaitingForUser | TurnState::Stopping => {
                WorkState::Working
            }
            TurnState::Finished => WorkState::Finished,
            TurnState::Stopped => WorkState::Stopped,
            TurnState::Failed if turn.failure.as_ref().is_some_and(|one| one.code == USAGE_LIMIT) => {
                let limit = agents_usage_store::limit(connection, turn.agent)?;
                if limit.is_some_and(|limit| limit.turn == turn.id) {
                    WorkState::AtLimit
                } else if let Some(next) = agents_store::continued_in(connection, turn.agent, turn.id)? {
                    turn = next;
                    continue;
                } else {
                    WorkState::Failed
                }
            }
            TurnState::Failed => WorkState::Failed,
        };
    };
    let reply = reply_in(connection, turn.id)?;
    Ok(Work { state, turn: Some(turn.id), failure: turn.failure, reply })
}
