use huxflux_files::{Who, use_file};
use huxflux_kernel::{Result, WorkspaceId};
use huxflux_protocol::SavedWork;
use huxflux_store::{NewEvent, Tx};

use crate::{
    workspaces_model::SavedCopy,
    workspaces_queries::workspace,
    workspaces_saved_store::{self, NewCopy},
};

/// Long enough to notice it and to go on with it, also after a holiday.
const KEPT_MS: i64 = 30 * 24 * 60 * 60 * 1000;

/// What keeps the file of one copy on the hub.
pub(crate) fn user_of(copy: i64) -> String {
    format!("saved_work:{copy}")
}

/// Remembers unfinished work that a machine has sent, and keeps its file.
pub(crate) fn keep_saved_work(
    tx: &mut Tx<'_>,
    id: WorkspaceId,
    SavedWork { pieces, file, now, .. }: SavedWork,
    is_spare: bool,
) -> Result<()> {
    let Some(workspace) = workspace(tx.connection(), id)? else { return Ok(()) };
    if let Some(now) = now {
        workspaces_saved_store::save_moment(tx.connection(), id, &now, tx.now().as_millisecond())?;
    }
    let Some(file) = file else { return Ok(()) };
    let (at_ms, hash) = (tx.now().as_millisecond(), file.hash);
    let new = NewCopy { pieces, file, at_ms, expires_at_ms: at_ms + KEPT_MS, is_spare };
    let copy = workspaces_saved_store::add(tx.connection(), id, new)?;
    use_file(tx, Who::Machine(workspace.machine), hash, &[Who::User], &user_of(copy.id))?;
    if is_spare { Ok(()) } else { tell(tx, id, copy) }
}

/// The files of the machine were lost, so what was only spare counts now.
pub(crate) fn need_spares(tx: &mut Tx<'_>, id: WorkspaceId) -> Result<()> {
    for copy in workspaces_saved_store::saved(tx.connection(), id, true)? {
        workspaces_saved_store::show(tx.connection(), copy.id)?;
        tell(tx, id, copy)?;
    }
    Ok(())
}

fn tell(tx: &mut Tx<'_>, id: WorkspaceId, copy: SavedCopy) -> Result<()> {
    let (topic, data) = (format!("workspace:{id}"), serde_json::to_value(copy)?);
    tx.publish(NewEvent { topic, kind: "workspace.saved", actor: None, data })
}
