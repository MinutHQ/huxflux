use huxflux_files::stop_using;
use huxflux_kernel::{Result, WorkspaceId};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};
use serde_json::json;

use crate::{commands::keep_saved_work::user_of, workspaces_saved_store};

/// The user doesn't need this copy of unfinished work any more. Succeeds if it is gone already.
pub fn delete_saved_work(tx: &mut Tx<'_>, caller: Caller, id: i64) -> Result<()> {
    caller.require_user()?;
    match workspaces_saved_store::workspace_of(tx.connection(), id)? {
        Some(workspace) => forget(tx, Some(caller.name()), workspace, id),
        None => Ok(()),
    }
}

/// Removes the copies whose time is over.
pub fn forget_old_work(tx: &mut Tx<'_>, now_ms: i64) -> Result<()> {
    for (workspace, id) in workspaces_saved_store::expired(tx.connection(), now_ms)? {
        forget(tx, None, workspace, id)?;
    }
    Ok(())
}

/// The service has the files of the machine, so nobody needs the hub's own copy.
pub(crate) fn drop_spares(tx: &mut Tx<'_>, workspace: WorkspaceId) -> Result<()> {
    for copy in workspaces_saved_store::saved(tx.connection(), workspace, true)? {
        workspaces_saved_store::remove(tx.connection(), copy.id)?;
        stop_using(tx, &user_of(copy.id))?;
    }
    workspaces_saved_store::forget_moment(tx.connection(), workspace)
}

fn forget(tx: &mut Tx<'_>, actor: Option<String>, workspace: WorkspaceId, id: i64) -> Result<()> {
    if let Some(was) = workspaces_saved_store::moment(tx.connection(), workspace)?
        && workspaces_saved_store::for_restore(tx.connection(), workspace, &was)?
            .iter()
            .any(|copy| copy.id == id && copy.pieces.contains(&was.files))
    {
        workspaces_saved_store::forget_moment(tx.connection(), workspace)?;
    }
    workspaces_saved_store::remove(tx.connection(), id)?;
    stop_using(tx, &user_of(id))?;
    let (topic, data) = (format!("workspace:{workspace}"), json!({ "id": id }));
    tx.publish(NewEvent { topic, kind: "workspace.saved_removed", actor, data })
}
