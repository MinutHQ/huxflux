use huxflux_agents::answer_question;
use huxflux_kernel::{ConnectionId, Error, OutsideRequestId, RequestId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;
use serde_json::Value;

use crate::connections_queries::progress;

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
    answer_question(tx, Caller::Outside(me), question, open.answer(content)?)
}
