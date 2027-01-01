use huxflux_agents::{MessageState, cancel_message, leave_words, stop_agent, waiting_messages};
use huxflux_kernel::{ConnectionId, OutsideRequestId, Result};
use huxflux_policy::Caller;
use huxflux_projects::{ProjectState, move_project};
use huxflux_store::Tx;
use huxflux_tasks::close_task;

use crate::{
    connections_model::Request,
    connections_queries::{find, now},
};

/// Stops the work of a request. Does nothing if it has ended.
pub fn stop_request(tx: &mut Tx<'_>, me: ConnectionId, id: OutsideRequestId) -> Result<()> {
    let request = find(tx.connection(), me, id)?;
    stop(tx, Caller::Outside(me), &request)
}

pub(crate) fn stop(tx: &mut Tx<'_>, caller: Caller, request: &Request) -> Result<()> {
    if now(tx.connection(), request.clone())?.state.has_ended() {
        return Ok(());
    }
    leave_words(tx.connection(), request.connection, request.agent)?;
    if let Some(project) = request.project {
        return move_project(tx, caller, project, ProjectState::Closed);
    }
    if let Some(task) = request.task {
        close_task(tx, caller, task)?;
    }
    if let Some(message) = request.message {
        let waiting = waiting_messages(tx.connection(), request.agent)?.into_iter();
        // Only in the queue. Stopping the agent would stop an earlier request.
        let mut queued = waiting.filter(|one| one.state == MessageState::Waiting && one.turn.is_none());
        if queued.any(|one| one.id == message) {
            return cancel_message(tx, caller, message);
        }
    }
    if now(tx.connection(), request.clone())?.state.has_ended() {
        return Ok(());
    }
    stop_agent(tx, caller, request.agent)
}
