//! Brings messages to bots and to the user, and stops bots and workers that go on without the user.

use huxflux_access::{bot_author, is_linked, is_muted, rights};
use huxflux_kernel::{AgentId, ConnectionId, EntryId, Error, Result};
use huxflux_protocol::{Author, Input, ItemKind, Tag, TurnEntry};
use huxflux_store::{NewEvent, Tx, current_seq};
use rusqlite::Connection;

use crate::{
    agents_authors::told,
    agents_callers::is_started_by,
    agents_entry_store,
    agents_events::AgentEvent,
    agents_flow::{publish_entry, start_next},
    agents_model::{AgentRecord, Message, MessageState, Turn, agent_not_found},
    agents_reading_store, agents_store,
    agents_tags::{HeldTalk, MOST_TALK, Mention, ToBot, bots_in, start_of, tagged_in},
    agents_tags_store::{self, SavedMention},
    agents_turn::TurnState,
};

/// Whether it is linked, so that the hub can reach it, and not muted here.
pub(crate) fn can_tag(connection: &Connection, bot: ConnectionId, chat: AgentId) -> Result<bool> {
    Ok(is_linked(connection, bot)?
        && rights(connection, bot).is_ok()
        && !is_muted(connection, bot, Some(chat))?)
}

pub(crate) fn check_can_tag(connection: &Connection, chat: AgentId, tags: &[Tag]) -> Result<()> {
    for bot in bots_in(tags) {
        if !is_linked(connection, bot)? || rights(connection, bot).is_err() {
            return Err(Error::not_found("bot_not_found", "There is no such bot that could be reached."));
        }
        if is_muted(connection, bot, Some(chat))? {
            return Err(Error::conflict("muted", "You have muted this bot. Let it write again first."));
        }
    }
    Ok(())
}

/// What the worker gets. It learns whom it can tag only from messages that concern it.
pub(crate) fn input(connection: &Connection, message: Message) -> Result<Input> {
    let mut names = Vec::new();
    for bot in bots_in(&message.tags) {
        names.push(bot_author(connection, bot)?.name);
    }
    if let Some(bot) = message.author.bot() {
        let agent = agents_store::agent(connection, message.agent)?.ok_or_else(agent_not_found)?;
        if !is_started_by(&agent, bot.id) {
            names.push(bot_author(connection, bot.id)?.name);
        }
    }
    let text = told(&message.author, message.text, &names);
    Ok(Input { id: message.id, text, files: message.files, command: message.command })
}

/// Counts one more message between a bot and the worker. True if it has to wait for the user.
pub(crate) fn count_talk(tx: &Tx<'_>, agent: AgentId) -> Result<bool> {
    let talked = agents_tags_store::talked(tx.connection(), agent)?;
    if talked >= MOST_TALK {
        return Ok(true);
    }
    agents_tags_store::set_talked(tx.connection(), agent, talked + 1)?;
    Ok(false)
}

/// A message that the worker isn't told about. It is part of the chat at once.
pub(crate) fn add_to_chat(tx: &mut Tx<'_>, message: &Message, key: Option<&str>) -> Result<()> {
    let agent = message.agent;
    let turn = agents_store::newest_turn(tx.connection(), agent)?.ok_or_else(|| {
        Error::conflict("not_started", "The worker has to start first. Then you can write to others here.")
    })?;
    agents_store::add_message(tx.connection(), message, key)?;
    agents_store::send_into(tx.connection(), message.id, turn.id, None)?;
    agents_store::save_message_state(tx.connection(), message.id, MessageState::Delivered)?;
    let now_ms = Some(tx.now().as_millisecond());
    let kind = ItemKind::Message.as_str();
    agents_entry_store::add_entry(tx.connection(), now_ms, (agent, turn.id), message.id, kind, None)?;
    publish_entry(tx, agent, message.id)
}

/// Brings an entry to those bots. The worker's go through the limit, and the user's don't.
pub(crate) fn pass_on(
    tx: &mut Tx<'_>,
    agent: AgentId,
    entry: EntryId,
    bots: impl IntoIterator<Item = ConnectionId>,
    by_worker: bool,
) -> Result<()> {
    for bot in bots {
        let is_held = by_worker && count_talk(tx, agent)?;
        agents_tags_store::add_to_bot(tx.connection(), &ToBot { entry, bot, agent, by_worker }, is_held)?;
        let event =
            if is_held { AgentEvent::TalkHeld { entry } } else { AgentEvent::BotTagged { entry, bot } };
        tx.publish(NewEvent::new(format!("agent:{agent}"), None, &event)?)?;
    }
    Ok(())
}

/// Puts it into "Needs you" until the user reacts.
pub(crate) fn mention(tx: &mut Tx<'_>, agent: AgentId, entry: EntryId, text: &str) -> Result<()> {
    let new = SavedMention { entry, agent, text: start_of(text) };
    agents_tags_store::add_mention(tx.connection(), &new)?;
    is_news(tx, agent)?;
    tx.publish(NewEvent::new(format!("agent:{agent}"), None, &AgentEvent::UserTagged { entry })?)
}

/// The chat is unread from here.
pub(crate) fn is_news(tx: &Tx<'_>, agent: AgentId) -> Result<()> {
    agents_reading_store::save_news(tx.connection(), agent, current_seq(tx.connection())?)
}

/// The user wrote something in this chat, so what waited there for the user goes on.
pub(crate) fn user_spoke(tx: &mut Tx<'_>, agent: AgentId) -> Result<()> {
    agents_tags_store::close_mentions_in(tx.connection(), agent)?;
    let_go_on(tx, agent)
}

/// Starts counting from nothing. Call `start_next` after it.
fn let_go_on(tx: &mut Tx<'_>, agent: AgentId) -> Result<()> {
    agents_tags_store::set_talked(tx.connection(), agent, 0)?;
    if agents_tags_store::release(tx.connection(), agent)? {
        tx.publish(NewEvent::new(format!("agent:{agent}"), None, &AgentEvent::TalkWentOn {})?)?;
    }
    Ok(())
}

/// Something came of it, such as a merged pull request, so a bot and the worker can go on.
pub fn work_finished(tx: &mut Tx<'_>, agent: AgentId) -> Result<()> {
    let_go_on(tx, agent)?;
    start_next(tx, agent)
}

/// A worker tags by name in its last words. Only in a chat where a bot takes part, so others never notice this.
pub(crate) fn worker_spoke(tx: &mut Tx<'_>, turn: &Turn) -> Result<()> {
    if turn.state != TurnState::Finished {
        return Ok(());
    }
    let agent = agents_store::agent(tx.connection(), turn.agent)?.ok_or_else(agent_not_found)?;
    let asked = agents_store::message(tx.connection(), turn.message)?;
    if asked
        .and_then(|message| message.author.bot().map(|bot| bot.id))
        .is_some_and(|bot| is_started_by(&agent, bot))
    {
        // The bot gets the result, which is a message too.
        count_talk(tx, agent.id)?;
    }
    let bots = bots_here(tx.connection(), &agent)?;
    if bots.is_empty() {
        return Ok(());
    }
    let Some(entry) = agents_tags_store::last_words(tx.connection(), turn.id)? else { return Ok(()) };
    let Some(text) = text_of(tx.connection(), entry)? else { return Ok(()) };
    let mut names = Vec::new();
    for bot in &bots {
        names.push((*bot, bot_author(tx.connection(), *bot)?.name));
    }
    let tagged = tagged_in(&text, &names);
    let mut to = Vec::new();
    for bot in tagged.bots {
        // The one that began this work gets the result anyway.
        if !is_started_by(&agent, bot) && can_tag(tx.connection(), bot, agent.id)? {
            to.push(bot);
        }
    }
    let user = tagged.user.then_some(Tag::User {});
    let tags: Vec<Tag> = user.into_iter().chain(to.iter().map(|bot| Tag::Bot { bot: *bot })).collect();
    if tags.is_empty() {
        return Ok(());
    }
    agents_tags_store::set_tags(tx.connection(), entry, &tags)?;
    if let Some(changed) = agents_entry_store::entry(tx.connection(), entry)? {
        let changed =
            TurnEntry { turn: changed.turn, id: entry, kind: changed.kind, content: changed.content };
        tx.publish(NewEvent::new(format!("agent:{}", agent.id), None, &AgentEvent::EntryChanged(changed))?)?;
    }
    if tagged.user {
        mention(tx, agent.id, entry, &text)?;
    }
    pass_on(tx, agent.id, entry, to, true)
}

/// Bots that began the work, or that were tagged before.
fn bots_here(connection: &Connection, agent: &AgentRecord) -> Result<Vec<ConnectionId>> {
    let mut bots = agents_tags_store::tagged_bots(connection, agent.id)?;
    bots.extend(agent.connection.filter(|id| is_started_by(agent, *id) && !bots.contains(id)));
    Ok(bots)
}

fn text_of(connection: &Connection, entry: EntryId) -> Result<Option<String>> {
    let found = agents_entry_store::entry(connection, entry)?;
    Ok(found.and_then(|entry| entry.content.get("text")?.as_str().map(ToOwned::to_owned)))
}

/// What waits to be sent to bots.
pub fn waiting_for_bots(connection: &Connection) -> Result<Vec<ToBot>> {
    agents_tags_store::waiting_for_bots(connection)
}

/// What a tagged bot gets to read: this entry and nothing else of the chat. Files are only named.
pub fn words_for_bot(connection: &Connection, entry: EntryId) -> Result<Option<String>> {
    let Some(mut text) = text_of(connection, entry)? else { return Ok(None) };
    let files = agents_store::message(connection, entry)?.map(|message| message.files).unwrap_or_default();
    for file in files {
        text.extend(["\n(attached here: ", &file.name, ")"]);
    }
    Ok(Some(text))
}

/// Where the user was tagged and hasn't reacted yet.
pub fn open_mentions(connection: &Connection) -> Result<Vec<Mention>> {
    let all = agents_tags_store::open_mentions(connection)?.into_iter();
    all.map(|SavedMention { entry, agent, text }| {
        let author = agents_store::message(connection, entry)?.map(|message| message.author);
        let bot = author.as_ref().and_then(Author::bot).map(|bot| bot.id);
        let can_answer = bot.map(|bot| can_tag(connection, bot, agent)).transpose()?.unwrap_or(false);
        Ok(Mention { entry, agent, author, can_answer, text })
    })
    .collect()
}

/// Chats where a bot and the worker wait for the user because they wrote each other too much. Each once.
pub fn held_talks(connection: &Connection) -> Result<Vec<HeldTalk>> {
    let mut talks: Vec<HeldTalk> = Vec::new();
    for ToBot { entry, bot, agent, .. } in agents_tags_store::held(connection, None)? {
        if !talks.iter().any(|talk| talk.agent == agent) {
            talks.push(HeldTalk { entry, agent, bot: bot_author(connection, bot)? });
        }
    }
    Ok(talks)
}

pub fn is_talk_held(connection: &Connection, agent: AgentId) -> Result<bool> {
    Ok(!agents_tags_store::held(connection, Some(agent))?.is_empty())
}
