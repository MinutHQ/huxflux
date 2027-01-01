use huxflux_access::{is_muted, rights};
use huxflux_kernel::{ConnectionId, EntryId, Result};
use huxflux_policy::Caller;
use huxflux_protocol::Tag;
use huxflux_store::{NewEvent, Tx};

use crate::{
    agents_authors::author,
    agents_callers::is_started_by,
    agents_events::AgentEvent,
    agents_flow::add_message,
    agents_model::{Delivery, Message, MessageState, agent_not_found},
    agents_queries::is_active,
    agents_store,
    agents_tags::{audience, is_for_worker},
    agents_tags_flow::{add_to_chat, count_talk, is_news, mention},
    agents_tags_store,
};

/// What a tagged bot says back.
#[derive(Clone, Debug)]
pub struct BotAnswer {
    pub text: String,
    /// Without one, it is for who tagged the bot.
    pub tags: Vec<Tag>,
    /// The same answer with the same key is added once.
    pub key: String,
    /// Nothing more comes.
    pub is_last: bool,
}

/// Adds it to the chat where the bot was tagged. Nothing happens if nobody waits for it any more, or if the bot was
/// muted or removed in the meantime.
pub fn add_bot_answer(tx: &mut Tx<'_>, bot: ConnectionId, to: EntryId, answer: BotAnswer) -> Result<()> {
    let Some(asked) = agents_tags_store::open_to_bot(tx.connection(), to, bot)? else { return Ok(()) };
    let agent = agents_store::agent(tx.connection(), asked.agent)?.ok_or_else(agent_not_found)?;
    if answer.is_last {
        agents_tags_store::finish_to_bot(tx.connection(), to, bot)?;
        let done = AgentEvent::BotAnswered { entry: to, bot };
        tx.publish(NewEvent::new(format!("agent:{}", agent.id), None, &done)?)?;
    }
    let is_unwelcome =
        rights(tx.connection(), bot).is_err() || is_muted(tx.connection(), bot, Some(agent.id))?;
    let is_known = agents_store::message_with_key(tx.connection(), agent.id, &answer.key)?.is_some();
    if is_unwelcome || is_known || answer.text.trim().is_empty() || !is_active(tx.connection(), agent.id)? {
        return Ok(());
    }
    let tags = audience(&answer.tags, asked.by_worker, is_started_by(&agent, bot));
    let to_worker = is_for_worker(&tags);
    let message = Message {
        id: EntryId::generate(),
        agent: agent.id,
        author: author(tx.connection(), Caller::Outside(bot), None)?,
        approval: None,
        about: None,
        held: to_worker && count_talk(tx, agent.id)?,
        tags: tags.clone(),
        text: answer.text,
        command: false,
        files: Vec::new(),
        state: MessageState::Waiting,
        sent_at_ms: tx.now().as_millisecond(),
        turn: None,
    };
    if to_worker {
        add_message(tx, &agent, &message, None, Delivery::NextTurn, Some(&answer.key))?;
    } else {
        add_to_chat(tx, &message, Some(&answer.key))?;
    }
    if answer.tags.contains(&Tag::User {}) {
        mention(tx, agent.id, message.id, &message.text)
    } else if tags.contains(&Tag::User {}) {
        is_news(tx, agent.id)
    } else {
        Ok(())
    }
}
