//! Merges of the work in a workspace into another line, and how they ended.

use huxflux_kernel::{Error, MergeId, Result, WorkspaceId};
use huxflux_protocol::{COMMAND_FAILED, Failure, MergeDone, RunnerEvent};
use huxflux_store::{NewEvent, Tx};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{workspaces_events::WorkspaceEvent, workspaces_lines_store, workspaces_store};

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize, ToSchema)]
pub struct NewMerge {
    /// The line that gets the work, such as a branch.
    pub into: String,
    /// Exactly this work. Without it, everything that is there now, and then all of it must be saved.
    pub revision: Option<String>,
    /// Where `into` starts if there is no such line yet.
    pub start: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum MergeState {
    Merging,
    Merged,
    /// Nothing was changed. `conflicts` has the files.
    Conflicts,
    Failed,
}

impl MergeState {
    pub(crate) const ALL: [Self; 4] = [Self::Merging, Self::Merged, Self::Conflicts, Self::Failed];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Merging => "merging",
            Self::Merged => "merged",
            Self::Conflicts => "conflicts",
            Self::Failed => "failed",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Merge {
    pub id: MergeId,
    pub workspace: WorkspaceId,
    pub into: String,
    /// What is or was merged. Missing until it is known.
    pub work: Option<String>,
    pub state: MergeState,
    /// What the line pointed to right after the merge.
    pub revision: Option<String>,
    /// Paths of files that were changed on both sides.
    pub conflicts: Vec<String>,
    pub failure: Option<Failure>,
    /// `user`, or the agent.
    pub asked_by: String,
    pub created_at_ms: i64,
}

pub(crate) fn merge_ended(tx: &mut Tx<'_>, merge: Merge, event: &RunnerEvent) -> Result<()> {
    let merge = if event.kind == COMMAND_FAILED {
        Merge { state: MergeState::Failed, failure: Some(event.content()?), ..merge }
    } else {
        match event.content()? {
            MergeDone::Merged { work, revision } => {
                Merge { state: MergeState::Merged, work: Some(work), revision: Some(revision), ..merge }
            }
            MergeDone::Conflicts { paths } => {
                Merge { state: MergeState::Conflicts, conflicts: paths, ..merge }
            }
        }
    };
    workspaces_store::save_merge(tx.connection(), &merge)?;
    if merge.state == MergeState::Merged
        && let Some(place) = workspaces_store::workspace(tx.connection(), merge.workspace)?
        && let Some(repository) = place.repository
    {
        workspaces_lines_store::save_machine(tx.connection(), repository, &merge.into, place.machine)?;
    }
    publish(tx, &merge, None)
}

pub(crate) fn publish(tx: &mut Tx<'_>, merge: &Merge, actor: Option<String>) -> Result<()> {
    tx.publish(NewEvent::new(
        format!("workspace:{}", merge.workspace),
        actor,
        &WorkspaceEvent::MergeChanged(merge.clone()),
    )?)
}

pub(crate) fn check_line(line: &str) -> Result<String> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('-') || line.contains(|c: char| c.is_control()) {
        return Err(Error::invalid("invalid_line", "Say which line gets the work, such as a branch."));
    }
    Ok(line.to_owned())
}
