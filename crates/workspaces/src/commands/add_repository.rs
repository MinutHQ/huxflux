use huxflux_kernel::{Error, MachineId, RepositoryId, Result, check_name};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    commands::set_repository_folder::set_repository_folder,
    workspaces_earlier_store::any_with_folder,
    workspaces_events::WorkspaceEvent,
    workspaces_model::{Repository, check_folder, check_url},
    workspaces_repositories_store::{self as store, save_repository, set_removed, with_url},
};

/// Without an address, it can only be used on machines that have a folder for it. One that was removed comes back with
/// its settings.
pub fn add_repository(
    tx: &mut Tx<'_>,
    caller: Caller,
    name: &str,
    url: Option<&str>,
) -> Result<RepositoryId> {
    add_repository_in(tx, caller, name, url, None)
}

/// The same with a folder on a machine, which also recognises a repository that was removed.
pub fn add_repository_in(
    tx: &mut Tx<'_>,
    caller: Caller,
    name: &str,
    url: Option<&str>,
    folder: Option<(MachineId, &str)>,
) -> Result<RepositoryId> {
    caller.require_user()?;
    let name = check_name(name)?.to_owned();
    let url = url.map(check_url).transpose()?.map(ToOwned::to_owned);
    let repository = if let Some(known) = known(tx, url.as_deref(), folder)? {
        if !set_removed(tx.connection(), known.id, false)? {
            return Err(Error::conflict("repository_exists", "This repository has already been added."));
        }
        let back = Repository { name, url: url.or(known.url.clone()), ..known };
        save_repository(tx.connection(), &back)?;
        back
    } else {
        let new = Repository { id: RepositoryId::generate(), name, url, base: None, folders: Vec::new() };
        store::add_repository(tx.connection(), &new)?;
        new
    };
    let id = repository.id;
    let event = WorkspaceEvent::RepositoryAdded(repository);
    tx.publish(NewEvent::new(format!("repository:{id}"), Some(caller.name()), &event)?)?;
    if let Some((machine, folder)) = folder {
        set_repository_folder(tx, caller, id, machine, folder)?;
    }
    Ok(id)
}

/// The address says it for certain. A folder can have another repository by now, if both have an address.
fn known(tx: &Tx<'_>, url: Option<&str>, folder: Option<(MachineId, &str)>) -> Result<Option<Repository>> {
    let by_url = url.map(|url| with_url(tx.connection(), url)).transpose()?.flatten();
    if by_url.is_some() {
        return Ok(by_url);
    }
    let Some((machine, folder)) = folder else { return Ok(None) };
    let Some(id) = any_with_folder(tx.connection(), machine, check_folder(folder)?)? else { return Ok(None) };
    let found = store::repository_by_id(tx.connection(), id)?;
    Ok(found.filter(|found| url.is_none() || found.url.is_none()))
}
