use huxflux_kernel::{Error, ImportId, Result};
use huxflux_machines::{check_account, machines};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    importer_chats_model::{ChatState, ImportedChat, NewChats, check_picked},
    importer_chats_queries::here,
    importer_chats_service::tell,
    importer_chats_store as store,
};

/// Copies chats that a harness has on a machine. That happens in the background, one after another, and goes on after a
/// restart. One that is here already or waits is left alone, so asking twice makes nothing twice. Returns what those have in
/// common that were picked together.
pub fn import_chats(tx: &mut Tx<'_>, caller: Caller, new: NewChats) -> Result<ImportId> {
    caller.require_user()?;
    let NewChats { machine, harness, account, import, chats } = new;
    check_picked(&chats)?;
    if !machines(tx.connection())?.iter().any(|known| known.id == machine) {
        return Err(Error::not_found("machine_not_found", "There is no such machine."));
    }
    check_account(tx.connection(), machine, &harness, account)?;
    let import = import.unwrap_or_else(ImportId::generate);
    for picked in chats {
        let known = store::find(tx.connection(), &harness, &picked.session)?;
        let waits = known.is_some_and(|known| known.state == ChatState::Waiting);
        if waits || here(tx.connection(), &harness, &picked.session)?.is_some() {
            continue;
        }
        let chat = ImportedChat {
            import: Some(import),
            // The database counts.
            position: 0,
            machine,
            harness: harness.clone(),
            account,
            session: picked.session,
            title: picked.title,
            folder: picked.folder,
            changed_at_ms: picked.changed_at_ms,
            stay: picked.stay,
            state: ChatState::Waiting,
            problem: None,
            code: None,
            can_try_again: false,
            agent: None,
            asked_at_ms: tx.now().as_millisecond(),
        };
        store::save(tx.connection(), &chat)?;
        tell(tx, Some(caller.name()), &chat.harness, &chat.session)?;
    }
    Ok(import)
}
