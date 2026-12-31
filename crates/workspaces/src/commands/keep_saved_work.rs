use huxflux_files::{Who, use_file};
use huxflux_kernel::{Result, WorkspaceId};
use huxflux_protocol::{SavedPlace, SavedWork};
use huxflux_store::{NewEvent, Tx};

use crate::{workspaces_model::SavedCopy, workspaces_queries::workspace, workspaces_saved_store};

/// Remembers where the machine has put unfinished work, and keeps the file if it is on the hub.
pub(crate) fn keep_saved_work(
    tx: &mut Tx<'_>,
    id: WorkspaceId,
    SavedWork { pieces, place, .. }: SavedWork,
) -> Result<()> {
    let (Some(workspace), Some(place)) = (workspace(tx.connection(), id)?, place) else { return Ok(()) };
    if let SavedPlace::File { hash, .. } = &place {
        use_file(tx, Who::Machine(workspace.machine), *hash, &[Who::User], &format!("workspace:{id}"))?;
    }
    let copy = SavedCopy { pieces, place, at_ms: tx.now().as_millisecond() };
    workspaces_saved_store::add(tx.connection(), id, &copy)?;
    let (topic, data) = (format!("workspace:{id}"), serde_json::to_value(copy)?);
    tx.publish(NewEvent { topic, kind: "workspace.saved", actor: None, data })
}
