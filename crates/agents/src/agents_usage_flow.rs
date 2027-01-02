//! Interrupts work at a usage limit, and continues it exactly once.

use huxflux_kernel::{AgentId, EntryId, Result};
use huxflux_protocol::{Author, Failure};
use huxflux_store::{NewEvent, Tx};

use crate::{
    agents_entry_store,
    agents_events::AgentEvent,
    agents_flow::{change_turn, set_message_state, start_turn},
    agents_model::{Message, MessageState, Turn, agent_not_found},
    agents_store,
    agents_turn::{Change, TurnState},
    agents_usage::{USAGE_LIMIT, UsageLimit},
    agents_usage_store, agents_versions_store,
};

/// Ends a turn that failed. At a usage limit, the queue then waits for the user's choice.
pub(crate) fn turn_failed(
    tx: &mut Tx<'_>,
    turn: &Turn,
    failure: Failure,
    resets_at_ms: Option<i64>,
) -> Result<()> {
    // One that the user is stopping has nothing to continue.
    if failure.code != USAGE_LIMIT || turn.state == TurnState::Stopping {
        return change_turn(tx, turn, Change::Failed, Some(failure));
    }
    let limit = UsageLimit {
        turn: turn.id,
        harness: turn.harness.clone(),
        account: turn.account,
        resets_at_ms,
        waiting: false,
    };
    save(tx, turn.agent, &limit)?;
    change_turn(tx, turn, Change::Failed, Some(failure))?;
    let agent = agents_store::agent(tx.connection(), turn.agent)?.ok_or_else(agent_not_found)?;
    // The user has already chosen another one while this turn was running.
    if agent.seat() == turn.seat() { Ok(()) } else { continue_work(tx, turn.agent) }
}

pub(crate) fn save(tx: &mut Tx<'_>, agent: AgentId, limit: &UsageLimit) -> Result<()> {
    agents_usage_store::save(tx.connection(), agent, limit)?;
    publish(tx, agent, Some(limit))
}

/// What was interrupted is given up. Returns it, or nothing if there is none.
pub(crate) fn close(tx: &mut Tx<'_>, agent: AgentId) -> Result<Option<UsageLimit>> {
    let limit = agents_usage_store::limit(tx.connection(), agent)?;
    if limit.is_some() {
        agents_usage_store::remove(tx.connection(), agent)?;
        publish(tx, agent, None)?;
    }
    Ok(limit)
}

/// Does nothing if the agent isn't held up, so it can't continue twice.
pub(crate) fn continue_work(tx: &mut Tx<'_>, id: AgentId) -> Result<()> {
    // It continues afterwards, if it is still there.
    if agents_versions_store::is_moving(tx.connection(), id)? {
        return Ok(());
    }
    let Some(limit) = close(tx, id)? else { return Ok(()) };
    let agent = agents_store::agent(tx.connection(), id)?.ok_or_else(agent_not_found)?;
    let turn = agents_store::turn(tx.connection(), limit.turn)?;
    let first = match turn {
        Some(turn) => agents_store::message(tx.connection(), turn.message)?,
        None => None,
    };
    let message = match first {
        // The agent did nothing about it yet, so it gets the same message, word for word.
        Some(first) if !agents_entry_store::has_reply(tx.connection(), limit.turn)? => {
            if first.state == MessageState::Failed {
                set_message_state(tx, &first, MessageState::Waiting)?;
            }
            first
        }
        _ => go_on_message(tx, id)?,
    };
    start_turn(tx, &agent, &message)
}

fn go_on_message(tx: &mut Tx<'_>, agent: AgentId) -> Result<Message> {
    let message = Message {
        id: EntryId::generate(),
        agent,
        author: Author::Huxflux {},
        tags: Vec::new(),
        held: false,
        approval: None,
        about: Some(USAGE_LIMIT.into()),
        text: "Continue.".into(),
        reply_to: None,
        command: false,
        files: Vec::new(),
        state: MessageState::Waiting,
        sent_at_ms: tx.now().as_millisecond(),
        turn: None,
    };
    agents_store::add_message(tx.connection(), &message, None)?;
    tx.publish(NewEvent::new(format!("agent:{agent}"), None, &AgentEvent::MessageSent(message.clone()))?)?;
    Ok(message)
}

/// Continues everyone whose limit has reset. Returns when the next one does.
pub(crate) fn continue_due(tx: &mut Tx<'_>) -> Result<Option<i64>> {
    let now_ms = tx.now().as_millisecond();
    let mut next = None;
    for held in agents_usage_store::waiting(tx.connection())? {
        match held.limit.continues_at_ms() {
            Some(at) if at <= now_ms => continue_work(tx, held.agent)?,
            Some(at) => next = Some(next.map_or(at, |next: i64| next.min(at))),
            None => {}
        }
    }
    Ok(next)
}

fn publish(tx: &mut Tx<'_>, agent: AgentId, limit: Option<&UsageLimit>) -> Result<()> {
    tx.publish(NewEvent::new(
        format!("agent:{agent}"),
        None,
        &AgentEvent::LimitChanged { usage_limit: limit.cloned() },
    )?)
}
