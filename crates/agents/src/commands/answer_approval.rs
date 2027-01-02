use huxflux_kernel::{EntryId, RequestId, Result};
use huxflux_policy::{Answer, Caller, answer_request};
use huxflux_protocol::Author;
use huxflux_sandboxes::note_user;
use huxflux_store::Tx;

use crate::{
    agents_flow::add_message,
    agents_model::{Delivery, Message, MessageState},
    agents_queries::has_workspace,
    agents_store,
};

/// Answers what an agent needs permission for, and tells the agent, so that it never has to ask again.
pub fn answer_approval(tx: &mut Tx<'_>, caller: Caller, id: RequestId, answer: Answer) -> Result<()> {
    let Some(request) = answer_request(tx, caller, id, answer)? else { return Ok(()) };
    let Some(agent) = agents_store::agent(tx.connection(), request.agent)? else { return Ok(()) };
    if !has_workspace(tx.connection(), &agent)? {
        return Ok(());
    }
    let text = match answer {
        Answer::Approve => format!("The user approved this. Do it again now: {}", request.summary),
        Answer::Decline => format!("The user said no to this: {}", request.summary),
    };
    let message = Message {
        id: EntryId::generate(),
        agent: agent.id,
        author: Author::Huxflux {},
        tags: Vec::new(),
        held: false,
        approval: Some(id),
        about: None,
        text,
        reply_to: None,
        command: false,
        files: Vec::new(),
        state: MessageState::Waiting,
        sent_at_ms: tx.now().as_millisecond(),
        turn: None,
    };
    add_message(tx, &agent, &message, None, Delivery::ThisTurn, None)?;
    note_user(tx, agent.machine)
}
