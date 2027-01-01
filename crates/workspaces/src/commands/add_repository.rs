use huxflux_kernel::{Error, RepositoryId, Result, check_name};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    workspaces_events::WorkspaceEvent,
    workspaces_model::{Repository, check_url},
    workspaces_repositories_store,
};

/// Without an address, it can only be used on machines that have a folder for it.
pub fn add_repository(
    tx: &mut Tx<'_>,
    caller: Caller,
    name: &str,
    url: Option<&str>,
) -> Result<RepositoryId> {
    caller.require_user()?;
    let name = check_name(name)?.to_owned();
    let url = url.map(check_url).transpose()?.map(ToOwned::to_owned);
    if let Some(url) = &url
        && workspaces_repositories_store::url_is_known(tx.connection(), url)?
    {
        return Err(Error::conflict("repository_exists", "This repository has already been added."));
    }
    let repository = Repository { id: RepositoryId::generate(), name, url, base: None, folders: Vec::new() };
    workspaces_repositories_store::add_repository(tx.connection(), &repository)?;
    tx.publish(NewEvent::new(
        format!("repository:{}", repository.id),
        Some(caller.name()),
        &WorkspaceEvent::RepositoryAdded(repository.clone()),
    )?)?;
    Ok(repository.id)
}
