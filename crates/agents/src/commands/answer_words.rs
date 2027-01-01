use huxflux_kernel::{ConnectionId, EntryId, Error, RequestId, Result};
use huxflux_policy::Caller;
use huxflux_protocol::Tag;
use huxflux_store::{NewEvent, Tx};

use crate::{
    agents_events::AgentEvent, agents_model::NewMessage, agents_tags::tags_of_bot, agents_tags_store,
    commands::send_message::send_message,
};

/// A bot answers the user or the worker, who wrote to it in a chat. Without `text`, it leaves that without an answer.
/// Returns the message that the worker gets, if it is for the worker.
pub fn answer_words(
    tx: &mut Tx<'_>,
    bot: ConnectionId,
    question: RequestId,
    text: Option<&str>,
) -> Result<Option<EntryId>> {
    let asked = agents_tags_store::waiting_for_bots(tx.connection())?;
    let asked =
        asked.into_iter().find(|one| one.question == question && one.bot == bot).ok_or_else(|| {
            Error::not_found("question_not_found", "Nobody asks this, or it was answered already.")
        })?;
    agents_tags_store::finish_to_bot(tx.connection(), asked.entry)?;
    let done = AgentEvent::BotAnswered { entry: asked.entry, bot };
    tx.publish(NewEvent::new(format!("agent:{}", asked.agent), None, &done)?)?;
    let Some(text) = text else { return Ok(None) };
    let mut tags = tags_of_bot(text);
    // The user asked, so an answer is only news, unless it asks something back.
    let is_answer = !asked.by_worker && tags.is_empty();
    if !asked.by_worker {
        tags = vec![Tag::User {}];
    }
    let new = NewMessage { text: text.into(), tags, is_answer, ..NewMessage::default() };
    let sent = send_message(tx, Caller::Outside(bot), asked.agent, new)?;
    Ok(asked.by_worker.then_some(sent))
}
