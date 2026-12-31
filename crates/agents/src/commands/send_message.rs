use huxflux_files::Who;
use huxflux_kernel::{AgentId, EntryId, Error, Result};
use huxflux_policy::Caller;
use huxflux_sandboxes::note_user;
use huxflux_store::Tx;
use huxflux_tools::role;

use crate::{
    agents_callers::check_can_message,
    agents_commands::{check_not_too_early, commands, is_command},
    agents_connections::check_work,
    agents_files::attach,
    agents_flow::add_message,
    agents_limits::check_room,
    agents_model::{Message, MessageState, NewMessage, agent_not_found, check_content},
    agents_queries::{has_workspace, leads},
    agents_store,
};

/// Saved before it is accepted, so a restart can't lose it.
pub fn send_message(tx: &mut Tx<'_>, caller: Caller, to: AgentId, new: NewMessage) -> Result<EntryId> {
    let agent = agents_store::agent(tx.connection(), to)?.ok_or_else(agent_not_found)?;
    let author = match caller {
        Caller::User | Caller::Outside(_) => None,
        Caller::Agent(subject) => Some(subject.agent),
    };
    let connection = match caller {
        Caller::Outside(id) => Some(id),
        _ => None,
    };
    let sender = author.map(|id| agents_store::agent(tx.connection(), id)).transpose()?.flatten();
    let leads = author.map(|author| leads(tx.connection(), author, to)).transpose()?.unwrap_or(false);
    check_can_message(caller, &agent, sender.as_ref().and_then(|sender| sender.started_by), leads)?;
    check_content(&new.text, new.files.len())?;
    if let Some(key) = &new.key
        && let Some(sent) = agents_store::message_with_key(tx.connection(), to, key)?
    {
        let has_same_files =
            sent.files.iter().map(|file| file.hash).eq(new.files.iter().map(|file| file.hash));
        return if sent.text == new.text
            && has_same_files
            && (sent.author, sent.connection) == (author, connection)
        {
            Ok(sent.id)
        } else {
            Err(Error::conflict("key_reused", "Another message was sent with this key."))
        };
    }
    if !has_workspace(tx.connection(), &agent)? {
        return Err(Error::conflict("no_workspace", "The agent has no workspace to work in."));
    }
    if caller != Caller::User {
        check_room(tx.connection(), role(tx.connection(), to)?.1, Some(to))?;
        if let Some(id) = agent.connection {
            check_work(tx.connection(), id, caller, Some(to))?;
        }
    }

    let id = EntryId::generate();
    let command = is_command(caller, &new, || commands(tx.connection(), to))?;
    let owner = sender.map_or(Who::User, |sender| Who::Machine(sender.machine));
    let readers = [Who::Machine(agent.machine), Who::User];
    let files = attach(tx, new.files, owner, &readers, &id.to_string())?;
    let message = Message {
        id,
        agent: to,
        author,
        connection,
        approval: None,
        about: None,
        text: new.text,
        command,
        files,
        state: MessageState::Waiting,
        sent_at_ms: tx.now().as_millisecond(),
        turn: None,
    };
    check_not_too_early(tx.connection(), &agent, &message)?;
    add_message(tx, &agent, &message, Some(caller.name()), new.delivery, new.key.as_deref())?;
    if caller == Caller::User {
        note_user(tx, agent.machine)?;
    }
    Ok(message.id)
}
