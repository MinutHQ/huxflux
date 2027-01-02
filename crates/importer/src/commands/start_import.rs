use huxflux_kernel::{Error, Result};
use huxflux_machines::machines;
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    importer_folder::check_folder,
    importer_model::{ImportState, NewImport},
    importer_service::tell,
    importer_store,
};

/// The import itself happens in the background, and goes on after a restart. What was imported before is left alone.
pub fn start_import(tx: &mut Tx<'_>, caller: Caller, new: &NewImport) -> Result<()> {
    caller.require_user()?;
    check_folder(&new.folder)?;
    if !machines(tx.connection())?.iter().any(|machine| machine.id == new.machine) {
        return Err(Error::not_found("machine_not_found", "There is no such machine."));
    }
    let last = importer_store::import(tx.connection())?;
    if last.is_some_and(|last| last.state == ImportState::Running) {
        return Err(Error::conflict("import_running", "An import is running already."));
    }
    importer_store::begin(tx.connection(), new, tx.now().as_millisecond())?;
    tell(tx, Some(caller.name()))
}
