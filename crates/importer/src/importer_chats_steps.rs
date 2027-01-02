//! Makes an agent of a chat, in one transaction with the record of that.

use huxflux_agents::{EarlierAgent, EarlierSession, import_agent};
use huxflux_kernel::{Error, RepositoryId, Result};
use huxflux_policy::Caller;
use huxflux_protocol::{ChatEntry, ChatRepository};
use huxflux_store::Tx;
use huxflux_workspaces::{NewRepository, add_repository_in, is_address, repository_like};

use crate::{
    importer_chats_model::{ChatState, ImportedChat, name_of, turns_of},
    importer_chats_queries::{can_stay, here},
    importer_chats_service::tell,
    importer_chats_store as store,
};

/// Only the user can ask for an import.
const BY: Caller = Caller::User;

/// All that the machine has of a chat.
pub(crate) struct WholeChat {
    pub(crate) said: Vec<ChatEntry>,
    pub(crate) repository: Option<ChatRepository>,
}

pub(crate) fn save(tx: &mut Tx<'_>, chat: ImportedChat, whole: WholeChat) -> Result<()> {
    let WholeChat { said, repository: home } = whole;
    let (harness, session) = (chat.harness.clone(), chat.session.clone());
    let known = store::find(tx.connection(), &harness, &session)?;
    if !known.is_some_and(|known| known.state == ChatState::Waiting) {
        // The user left it out while it was read.
        return Ok(());
    }
    // It can have come here in another way since the user picked it.
    let agent = if let Some(agent) = here(tx.connection(), &harness, &session)? {
        agent
    } else {
        let turns = turns_of(said, chat.changed_at_ms.unwrap_or_else(|| tx.now().as_millisecond()));
        if turns.is_empty() {
            return Err(Error::conflict("empty_chat", "Nothing was said in this chat."));
        }
        let stays = chat.stay && can_stay(tx.connection(), chat.machine, &chat.folder, home.as_ref())?;
        let repository = home.as_ref().map(|home| repository(tx, &chat.machine, home)).transpose()?;
        let earlier = EarlierAgent {
            name: name_of(chat.title.as_deref(), &turns),
            harness: chat.harness,
            account: chat.account,
            machine: chat.machine,
            repository,
            folder: Some(chat.folder),
            can_use_folder: stays,
            base: None,
            // New work starts from the newest main line, and not from an old copy of it.
            line: home.filter(|home| !home.is_main_line).and_then(|home| home.line),
            started_by: None,
            session: Some(EarlierSession { session: chat.session, tokens: None, size: None }),
            turns,
        };
        import_agent(tx, BY, earlier)?
    };
    store::done(tx.connection(), &harness, &session, agent)?;
    tell(tx, None, &harness, &session)
}

/// Adds it if this hub doesn't have it. One that it has stays as it is.
fn repository(
    tx: &mut Tx<'_>,
    machine: &huxflux_kernel::MachineId,
    home: &ChatRepository,
) -> Result<RepositoryId> {
    let folder = (*machine, home.folder.as_str());
    if let Some(known) = repository_like(tx.connection(), home.url.as_deref(), folder)? {
        return Ok(known);
    }
    let name = home.folder.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next();
    let name = name.filter(|name| !name.is_empty()).unwrap_or("repository");
    let name: String = name.chars().take(100).collect();
    // Others, such as a folder on this computer, mean nothing to another machine.
    let url = home.url.as_deref().filter(|url| is_address(url));
    let new = NewRepository { name: &name, url, folder: Some(folder), base: None };
    Ok(add_repository_in(tx, BY, new)?.id)
}
