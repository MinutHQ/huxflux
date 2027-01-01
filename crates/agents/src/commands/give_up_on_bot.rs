use huxflux_access::bot_author;
use huxflux_kernel::{ConnectionId, EntryId, Result};
use huxflux_protocol::ItemKind;
use huxflux_store::{NewEvent, Tx};
use serde_json::json;

use crate::{
    agents_entry_store, agents_events::AgentEvent, agents_flow::publish_entry, agents_store,
    agents_tags_flow::is_news, agents_tags_store,
};

/// A tagged bot can't be reached or doesn't answer. The user sees why in the chat.
pub fn give_up_on_bot(tx: &mut Tx<'_>, bot: ConnectionId, to: EntryId, why: &str) -> Result<()> {
    let Some(asked) = agents_tags_store::open_to_bot(tx.connection(), to, bot)? else { return Ok(()) };
    let agent = asked.agent;
    agents_tags_store::finish_to_bot(tx.connection(), to, bot)?;
    let done = AgentEvent::BotAnswered { entry: to, bot };
    tx.publish(NewEvent::new(format!("agent:{agent}"), None, &done)?)?;
    let Some(turn) = agents_store::newest_turn(tx.connection(), agent)? else { return Ok(()) };
    let name = bot_author(tx.connection(), bot)?.name;
    let (id, now_ms) = (EntryId::generate(), Some(tx.now().as_millisecond()));
    let content = json!({ "text": format!("{name} didn't get this message or can't answer it. {why}") });
    let kind = ItemKind::Notice.as_str();
    agents_entry_store::add_entry(tx.connection(), now_ms, (agent, turn.id), id, kind, Some(&content))?;
    publish_entry(tx, agent, id)?;
    is_news(tx, agent)
}
