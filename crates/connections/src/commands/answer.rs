use huxflux_agents::{answer_question, answer_words};
use huxflux_kernel::{ConnectionId, Error, OutsideRequestId, RequestId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;
use serde_json::Value;

use crate::{
    connections_model::{Question, Request},
    connections_queries::progress,
    connections_store,
};

/// Without `content`, the question is turned down. One that isn't open any more is refused.
pub fn answer(
    tx: &mut Tx<'_>,
    me: ConnectionId,
    id: OutsideRequestId,
    question: RequestId,
    content: Option<&Value>,
) -> Result<()> {
    let progress = progress(tx.connection(), me, id)?;
    let open = progress.questions.iter().find(|open| open.id == question).ok_or_else(|| {
        Error::not_found("question_not_found", "Nobody asks this, or it was answered already.")
    })?;
    if !open.is_words {
        return answer_question(tx, Caller::Outside(me), question, open.answer(content)?);
    }
    let to_agent = answer_words(tx, me, question, Question::words_back(content)?)?;
    let request = progress.request;
    if to_agent.is_some() && request.task.is_none() && request.project.is_none() {
        // It goes on, and ends with what comes of the answer.
        connections_store::save(tx.connection(), &Request { message: to_agent, ..request })?;
    }
    Ok(())
}
