use huxflux_kernel::{RepositoryId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    workspaces_events::WorkspaceEvent, workspaces_model::repository_not_found, workspaces_repositories_store,
};

/// Takes a repository from the list, and nothing new starts in it. Its workspaces stay, so that archived chats can go
/// on. The caller archives those that are still there.
pub fn hide_repository(tx: &mut Tx<'_>, caller: Caller, id: RepositoryId) -> Result<()> {
    caller.require_user()?;
    if !workspaces_repositories_store::set_removed(tx.connection(), id, true)? {
        return Err(repository_not_found());
    }
    let event = WorkspaceEvent::RepositoryRemoved {};
    tx.publish(NewEvent::new(format!("repository:{id}"), Some(caller.name()), &event)?)
}
