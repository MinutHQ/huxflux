//! The changed files of a workspace, as its machine last reported them.

use std::collections::BTreeMap;

use huxflux_kernel::{Error, MachineId, Result, WorkspaceId};
use huxflux_machines::send_command;
use huxflux_protocol::{Change, FOLLOW_CHANGES, Failure, FollowChanges, WorkspaceChanges};
use huxflux_store::{NewEvent, Tx};
use serde::Serialize;
use serde_json::json;
use utoipa::ToSchema;

use crate::{
    workspaces_model::{Workspace, WorkspaceState},
    workspaces_store,
};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct ChangedFiles {
    /// Sorted by path.
    pub files: Vec<Change>,
    #[serde(flatten)]
    pub reading: Reading,
}

/// How far the list can be trusted.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, ToSchema)]
#[schema(as = ChangesReading)]
pub struct Reading {
    /// When the list last changed or was read in full. Missing if that never happened.
    pub read_at_ms: Option<i64>,
    /// How many more files changed than fit in the list.
    pub left_out: u64,
    /// Why the files couldn't be read. The list is then out of date.
    pub failure: Option<Failure>,
    /// Why the machine can't notice changes at once. It then looks every few seconds.
    pub delayed: Option<Failure>,
}

/// Content of a `workspace.changes` event. Apply it to the list you have.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
struct News {
    files: Vec<Change>,
    /// Paths that are no longer changed.
    gone: Vec<String>,
    #[serde(flatten)]
    reading: Reading,
}

pub(crate) fn changes_reported(
    tx: &mut Tx<'_>,
    machine: MachineId,
    reported: WorkspaceChanges,
) -> Result<()> {
    let id = reported.workspace;
    workspaces_store::workspace(tx.connection(), id)?
        .filter(|known| known.machine == machine && known.state != WorkspaceState::Removed)
        .ok_or_else(|| Error::not_found("workspace_not_found", "This machine has no such workspace."))?;
    let WorkspaceChanges { all, files, gone, left_out, failure, delayed, .. } = reported;
    let read_at_ms = if failure.is_none() {
        Some(tx.now().as_millisecond())
    } else {
        workspaces_store::reading(tx.connection(), id)?.read_at_ms
    };
    let reading = Reading { read_at_ms, left_out, failure, delayed };
    let (files, gone) =
        if all { compare(workspaces_store::changes(tx.connection(), id)?, files) } else { (files, gone) };
    workspaces_store::save_changes(tx.connection(), id, &files, &gone, &reading)?;
    let news = News { files, gone, reading };
    tx.publish(NewEvent {
        topic: format!("workspace:{id}"),
        kind: "workspace.changes",
        actor: None,
        data: serde_json::to_value(news)?,
    })
}

/// What clients don't have yet, and what they must remove.
fn compare(known: Vec<Change>, now: Vec<Change>) -> (Vec<Change>, Vec<String>) {
    let mut known: BTreeMap<String, Change> =
        known.into_iter().map(|change| (change.path.clone(), change)).collect();
    let new = now.into_iter().filter(|change| known.remove(&change.path).as_ref() != Some(change)).collect();
    (new, known.into_keys().collect())
}

/// Tells the machine whether an app shows this workspace, if that changed.
pub(crate) fn set_shown(tx: &mut Tx<'_>, id: WorkspaceId, shown: bool) -> Result<()> {
    if workspaces_store::is_shown(tx.connection(), id)? == shown {
        return Ok(());
    }
    workspaces_store::save_shown(tx.connection(), id, shown)?;
    tx.publish(NewEvent {
        topic: format!("workspace:{id}"),
        kind: "workspace.shown",
        actor: None,
        data: json!({ "shown": shown }),
    })?;
    match workspaces_store::workspace(tx.connection(), id)? {
        Some(workspace) if workspace.state == WorkspaceState::Ready => tell_machine(tx, &workspace, shown),
        // When it gets ready, `prepared` does it.
        _ => Ok(()),
    }
}

pub(crate) fn prepared(tx: &mut Tx<'_>, workspace: &Workspace) -> Result<()> {
    if workspaces_store::is_shown(tx.connection(), workspace.id)? {
        tell_machine(tx, workspace, true)?;
    }
    Ok(())
}

fn tell_machine(tx: &mut Tx<'_>, workspace: &Workspace, follow: bool) -> Result<()> {
    let content = FollowChanges { workspace: workspace.id, follow };
    send_command(tx, workspace.machine, FOLLOW_CHANGES, serde_json::to_value(content)?).map(drop)
}

#[cfg(test)]
mod tests {
    use huxflux_protocol::ChangeKind;

    use super::*;

    #[test]
    fn clients_get_only_the_difference() {
        let of = |path: &str, kind| Change { path: path.into(), kind, lines: None };
        let known = vec![of("a", ChangeKind::Added), of("b", ChangeKind::Added), of("c", ChangeKind::Added)];
        let now = vec![of("a", ChangeKind::Added), of("b", ChangeKind::Edited), of("d", ChangeKind::Added)];
        let (new, gone) = compare(known, now);
        assert_eq!(new, [of("b", ChangeKind::Edited), of("d", ChangeKind::Added)]);
        assert_eq!(gone, ["c"]);
    }
}
