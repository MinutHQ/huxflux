use huxflux_access::check_not_muted;
use huxflux_files::Who;
use huxflux_kernel::{AgentId, EntryId, Error, Result};
use huxflux_policy::Caller;
use huxflux_protocol::{Author, Tag};
use huxflux_sandboxes::note_user;
use huxflux_store::Tx;
use huxflux_tools::role;

use crate::{
    agents_archive_flow::bring_back,
    agents_archive_store::is_archived,
    agents_authors::{author, is_same},
    agents_callers::check_can_message,
    agents_commands::{check_not_too_early, commands, is_command},
    agents_connections::check_work,
    agents_files::attach,
    agents_flow::{add_message, start_next},
    agents_limits::check_room,
    agents_model::{Message, MessageState, NewMessage, agent_not_found, check_content},
    agents_queries::{has_workspace, leads},
    agents_replies::quote,
    agents_store,
    agents_tags::{bots_in, checked, is_for_worker},
    agents_tags_flow::{
        add_to_chat, check_can_tag, count_talk, is_news, is_talk_held, mention, pass_on, user_spoke,
    },
};

/// Saved before it is accepted, so a restart can't lose it.
pub fn send_message(tx: &mut Tx<'_>, caller: Caller, to: AgentId, new: NewMessage) -> Result<EntryId> {
    let agent = agents_store::agent(tx.connection(), to)?.ok_or_else(agent_not_found)?;
    let sender = match caller {
        Caller::Agent(subject) => agents_store::agent(tx.connection(), subject.agent)?,
        Caller::User | Caller::Outside(_) => None,
    };
    let leads = sender.as_ref().map(|sender| leads(tx.connection(), sender.id, to)).transpose()?;
    let started_by = sender.as_ref().and_then(|sender| sender.started_by);
    check_can_message(caller, &agent, started_by, leads.unwrap_or(false))?;
    let author = author(tx.connection(), caller)?;
    let tags = checked(caller, &new.tags)?;
    let to_worker = is_for_worker(&tags);
    check_content(&new.text, new.files.len())?;
    if let Some(sent) = sent_before(tx, to, &new, &author, &tags)? {
        return Ok(sent);
    }
    let reply_to = quote(tx.connection(), caller, to, &new)?;
    if !has_workspace(tx.connection(), &agent)? {
        return Err(Error::conflict("no_workspace", "The agent has no workspace to work in."));
    }
    if let Caller::Outside(id) = caller {
        check_not_muted(tx.connection(), id, Some(to))?;
        if to_worker && is_talk_held(tx.connection(), to)? {
            return Err(Error::conflict(
                "waits_for_user",
                "You and the worker wrote a lot. Wait for the user.",
            ));
        }
    }
    wake(tx, caller, to)?;
    check_can_tag(tx.connection(), &agent, &tags)?;
    if caller != Caller::User {
        check_room(tx.connection(), role(tx.connection(), to)?.1, Some(to))?;
        if let Some(id) = agent.connection {
            check_work(tx.connection(), id, caller, Some(to))?;
        }
    }

    let id = EntryId::generate();
    let command =
        to_worker && reply_to.is_none() && is_command(caller, &new, || commands(tx.connection(), to))?;
    let owner = sender.map_or(Who::User, |sender| Who::Machine(sender.machine));
    let readers = [Who::Machine(agent.machine), Who::User];
    let files = attach(tx, new.files, owner, &readers, &id.to_string())?;
    let message = Message {
        id,
        agent: to,
        author,
        held: to_worker && matches!(caller, Caller::Outside(_)) && count_talk(tx, to)?,
        tags: tags.clone(),
        approval: None,
        about: None,
        text: new.text,
        reply_to,
        command,
        files,
        state: MessageState::Waiting,
        sent_at_ms: tx.now().as_millisecond(),
        turn: None,
    };
    check_not_too_early(tx.connection(), &agent, &message)?;
    if caller == Caller::User {
        user_spoke(tx, to)?;
    }
    if to_worker {
        add_message(tx, &agent, &message, Some(caller.name()), new.delivery, new.key.as_deref())?;
    } else {
        add_to_chat(tx, &message, new.key.as_deref())?;
        start_next(tx, to)?;
    }
    for bot in bots_in(&tags) {
        pass_on(tx, to, id, bot, false)?;
    }
    if let Caller::Outside(_) = caller
        && tags.contains(&Tag::User {})
    {
        if new.is_answer { is_news(tx, to)? } else { mention(tx, to, id, &message.text)? }
    }
    if caller == Caller::User {
        note_user(tx, agent.machine)?;
    }
    Ok(message.id)
}

/// Only the user can bring an archived chat back.
fn wake(tx: &mut Tx<'_>, caller: Caller, to: AgentId) -> Result<()> {
    if caller == Caller::User || !is_archived(tx.connection(), to)? {
        return bring_back(tx, caller, to);
    }
    Err(Error::conflict("agent_archived", "The user has archived this chat."))
}

fn sent_before(
    tx: &mut Tx<'_>,
    to: AgentId,
    new: &NewMessage,
    author: &Author,
    tags: &[Tag],
) -> Result<Option<EntryId>> {
    let Some(key) = &new.key else { return Ok(None) };
    let Some(sent) = agents_store::message_with_key(tx.connection(), to, key)? else { return Ok(None) };
    let has_same_files = sent.files.iter().map(|file| file.hash).eq(new.files.iter().map(|file| file.hash));
    let answers = |sent: &Message| sent.reply_to.as_ref().map(|quote| quote.entry);
    let has_same_reply = answers(&sent) == new.reply_to.as_ref().map(|reply| reply.entry);
    if sent.text == new.text
        && has_same_reply
        && sent.tags == tags
        && has_same_files
        && is_same(&sent.author, author)
    {
        Ok(Some(sent.id))
    } else {
        Err(Error::conflict("key_reused", "Another message was sent with this key."))
    }
}
