use huxflux_kernel::{Result, WorkspaceId};
use huxflux_machines::send_command;
use huxflux_protocol::{RENAME_LINE, RenameLine};
use huxflux_store::Tx;

use crate::{
    workspaces_model::{WorkspaceState, is_numbered},
    workspaces_store::{self, free_line},
};

/// Names the line after the work, once and only while nobody else can know it. Call it again when the workspace is
/// ready. Part of naming an agent, so the caller must have checked that this is allowed.
pub fn rename_line(tx: &mut Tx<'_>, id: WorkspaceId, wanted: &str) -> Result<()> {
    let Some(known) = workspaces_store::workspace(tx.connection(), id)? else { return Ok(()) };
    let (Some(repository), Some(line), None, WorkspaceState::Ready) =
        (known.repository, &known.line, &known.used_folder, known.state)
    else {
        return Ok(());
    };
    if !workspaces_store::name_line(tx.connection(), id)? || is_numbered(line, wanted) {
        return Ok(());
    }
    if !workspaces_store::published(tx.connection(), id)?.is_empty() {
        return Ok(());
    }
    // The machine checks everything again, because it knows best.
    let line = free_line(tx.connection(), repository, wanted)?;
    let rename = serde_json::to_value(RenameLine { workspace: id, line })?;
    send_command(tx, known.machine, RENAME_LINE, rename).map(drop)
}
