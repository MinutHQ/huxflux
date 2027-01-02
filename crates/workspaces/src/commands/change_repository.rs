use huxflux_kernel::{RepositoryId, Result, check_name};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    workspaces_events::WorkspaceEvent, workspaces_merges::check_line, workspaces_model::Repository,
    workspaces_queries, workspaces_repositories_store,
};

/// The base is for workspaces that are made from now on. Work that is going on keeps its own.
pub fn change_repository(
    tx: &mut Tx<'_>,
    caller: Caller,
    id: RepositoryId,
    name: &str,
    base: Option<&str>,
) -> Result<()> {
    caller.require_user()?;
    let known = workspaces_queries::repository(tx.connection(), id)?;
    let changed = Repository {
        name: check_name(name)?.to_owned(),
        base: base.map(check_line).transpose()?,
        ..known.clone()
    };
    if changed == known {
        return Ok(());
    }
    workspaces_repositories_store::save_repository(tx.connection(), &changed)?;
    let event = WorkspaceEvent::RepositoryChanged(changed);
    tx.publish(NewEvent::new(format!("repository:{id}"), Some(caller.name()), &event)?)
}
