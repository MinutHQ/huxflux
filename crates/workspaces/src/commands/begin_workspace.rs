use huxflux_files::{Who, use_file};
use huxflux_kernel::{Result, WorkspaceId};
use huxflux_machines::send_command;
use huxflux_protocol::{PREPARE_WORKSPACE, PrepareWorkspace, Restore};
use huxflux_store::Tx;

use crate::{
    commands::{create_workspace::source, keep_saved_work::user_of},
    workspaces_earlier_store,
    workspaces_model::{Workspace, WorkspaceState},
    workspaces_reactions::save_and_publish,
    workspaces_saved_store, workspaces_store,
};

/// Prepares a planned workspace, because its agent has something to do. Does nothing in any other state. If it fails,
/// nothing has changed, so it can be tried again.
pub fn begin_workspace(tx: &mut Tx<'_>, id: WorkspaceId) -> Result<()> {
    let known = workspaces_store::workspace(tx.connection(), id)?;
    let Some(planned) = known.filter(|known| known.state == WorkspaceState::Planned) else { return Ok(()) };
    let prepare = PrepareWorkspace {
        workspace: id,
        repository: planned.repository.map(|id| source(tx.connection(), planned.machine, id)).transpose()?,
        line: planned.line.clone(),
        base: planned.base.clone(),
        from: workspaces_earlier_store::from(tx.connection(), id)?,
        direct: false,
        copy: None,
        restore: restore(tx, &planned)?,
    };
    let command = send_command(tx, planned.machine, PREPARE_WORKSPACE, serde_json::to_value(prepare)?)?;
    save_and_publish(tx, &Workspace { state: WorkspaceState::Preparing, ..planned }, Some(command))
}

/// The work that was saved when its last place went away. The machine may then read the files.
fn restore(tx: &mut Tx<'_>, planned: &Workspace) -> Result<Option<Restore>> {
    let Some(was) = workspaces_saved_store::moment(tx.connection(), planned.id)? else { return Ok(None) };
    let copies = workspaces_saved_store::for_restore(tx.connection(), planned.id, &was)?;
    for copy in &copies {
        let reader = [Who::Machine(planned.machine)];
        use_file(tx, Who::User, copy.file.hash, &reader, &user_of(copy.id))?;
    }
    Ok(Some(Restore { was, files: copies.into_iter().map(|copy| copy.file).collect() }))
}
