use std::time::Duration;

use huxflux_agents::{agent_with_session, is_kept};
use huxflux_kernel::{AgentId, Error, MachineId, Result};
use huxflux_machines::{Live, check_account};
use huxflux_policy::Caller;
use huxflux_protocol::{ChatList, ChatOnMachine, ChatRepository, LIST_CHATS, ListChats, has_words};
use huxflux_sandboxes::wake_sandbox;
use huxflux_store::Store;
use huxflux_workspaces::{folder_is_used, repository_like};
use rusqlite::Connection;

use crate::{
    importer_chats_model::{ChatImport, ImportedChat, SavedChat, SavedChats, WhichChats, WhichImported},
    importer_chats_store,
};

/// The first time, the machine may have to download a part of the harness.
const PATIENCE: Duration = Duration::from_mins(2);

/// Those that the user picked, the newest first.
pub fn imported_chats(connection: &Connection, which: &WhichImported) -> Result<Vec<ImportedChat>> {
    importer_chats_store::chats(connection, which)
}

/// The newest first.
pub fn chat_imports(connection: &Connection) -> Result<Vec<ChatImport>> {
    importer_chats_store::imports(connection)
}

/// Asks the machine. It reads them and changes nothing.
pub async fn saved_chats(
    store: &Store,
    live: &Live,
    machine: MachineId,
    which: WhichChats,
) -> Result<SavedChats> {
    let WhichChats { harness, account, after, text } = which;
    let name = harness.clone();
    store.read(move |connection| check_account(connection, machine, &name, account)).await?;
    live.note_use(machine, store.clock.now().as_millisecond());
    let content = ListChats { harness: harness.clone(), account, after, text: text.clone() };
    let ChatList { mut chats, next } = match live.ask(machine, LIST_CHATS, &content, PATIENCE).await {
        Err(error) if error.code() == "machine_not_connected" => {
            return Err(waking(store, machine).await?.unwrap_or(error));
        }
        answer => answer?,
    };
    if let Some(text) = text {
        chats.retain(|chat| has_words(&text, chat.title.as_deref(), &chat.folder));
    }
    let describe = move |connection: &Connection| {
        chats.into_iter().map(|chat| described(connection, machine, &harness, chat)).collect()
    };
    Ok(SavedChats { chats: store.read(describe).await?, next })
}

/// Starts a sandbox that was paused.
async fn waking(store: &Store, machine: MachineId) -> Result<Option<Error>> {
    let is_waking = store.write(move |tx| wake_sandbox(tx, Caller::User, machine)).await?;
    let text = "The sandbox was paused and starts now. Try again in a moment.";
    Ok(is_waking.then(|| Error::conflict("sandbox_waking", text)))
}

/// The agent that has this chat, if the user hasn't deleted it.
pub(crate) fn here(connection: &Connection, harness: &str, session: &str) -> Result<Option<AgentId>> {
    let imported = importer_chats_store::find(connection, harness, session)?.and_then(|chat| chat.agent);
    if let Some(agent) = imported
        && is_kept(connection, agent)?
    {
        return Ok(Some(agent));
    }
    agent_with_session(connection, harness, session)
}

/// A folder inside a repository or of another worker can't be the workspace of an agent.
pub(crate) fn can_stay(
    connection: &Connection,
    machine: MachineId,
    folder: &str,
    repository: Option<&ChatRepository>,
) -> Result<bool> {
    Ok(repository.is_some_and(|one| one.is_top) && !folder_is_used(connection, machine, folder)?)
}

fn described(
    connection: &Connection,
    machine: MachineId,
    harness: &str,
    chat: ChatOnMachine,
) -> Result<SavedChat> {
    let ChatOnMachine { session, folder, title, changed_at_ms, has_folder, repository } = chat;
    let known = repository
        .as_ref()
        .map(|one| repository_like(connection, one.url.as_deref(), (machine, &one.folder)))
        .transpose()?;
    Ok(SavedChat {
        can_stay: can_stay(connection, machine, &folder, repository.as_ref())?,
        agent: here(connection, harness, &session)?,
        repository_id: known.flatten(),
        session,
        title,
        folder,
        has_folder,
        changed_at_ms,
        repository,
    })
}
