use huxflux_kernel::{Error, RepositoryId, Result, check_name};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    workspaces_events::WorkspaceEvent,
    workspaces_model::{Repository, check_url},
    workspaces_repositories_store,
};

/// Without an address, it can only be used on machines that have a folder for it. One that was removed comes back with
/// its settings.
pub fn add_repository(
    tx: &mut Tx<'_>,
    caller: Caller,
    name: &str,
    url: Option<&str>,
) -> Result<RepositoryId> {
    caller.require_user()?;
    let name = check_name(name)?.to_owned();
    let url = url.map(check_url).transpose()?.map(ToOwned::to_owned);
    let known = match &url {
        Some(url) => workspaces_repositories_store::with_url(tx.connection(), url)?,
        None => None,
    };
    let repository = if let Some(known) = known {
        if !workspaces_repositories_store::set_removed(tx.connection(), known.id, false)? {
            return Err(Error::conflict("repository_exists", "This repository has already been added."));
        }
        let back = Repository { name, ..known };
        workspaces_repositories_store::save_repository(tx.connection(), &back)?;
        back
    } else {
        let new = Repository { id: RepositoryId::generate(), name, url, base: None, folders: Vec::new() };
        workspaces_repositories_store::add_repository(tx.connection(), &new)?;
        new
    };
    tx.publish(NewEvent::new(
        format!("repository:{}", repository.id),
        Some(caller.name()),
        &WorkspaceEvent::RepositoryAdded(repository.clone()),
    )?)?;
    Ok(repository.id)
}
