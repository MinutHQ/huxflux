//! What makes a new workspace usable, such as installing packages. The user writes it once for a repository.

use huxflux_kernel::{Error, Result, TerminalId, WorkspaceId};
use huxflux_protocol::{COMMAND_FAILED, Failure, RunnerEvent, SetupDone};
use huxflux_store::{NewEvent, Tx};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{workspaces_events::WorkspaceEvent, workspaces_setup_store};

const LONGEST: usize = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct SetupScript {
    /// For the shell of the machine, in the workspace's folder. It works if it ends with 0.
    pub script: String,
    /// Whether messages wait until it has ended. They go on if it fails.
    pub wait: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum SetupState {
    Running,
    Done,
    Failed,
}

/// How the script did in one workspace, the last time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Setup {
    pub state: SetupState,
    /// Shows what it prints. Closing it ends the script, and so the wait for it.
    pub terminal: TerminalId,
    /// Whether messages wait for it.
    pub wait: bool,
    /// Missing if it was ended from outside.
    pub exit: Option<i32>,
    /// The end of what it printed, once it has ended.
    pub output: String,
    /// Why it could not run.
    pub failure: Option<Failure>,
}

impl SetupState {
    pub(crate) const ALL: [Self; 3] = [Self::Running, Self::Done, Self::Failed];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }
}

/// `None` removes it.
pub(crate) fn checked(script: SetupScript) -> Result<Option<SetupScript>> {
    Ok(checked_script(&script.script)?.is_some().then_some(script))
}

/// `None` if there is nothing in it.
pub(crate) fn checked_script(script: &str) -> Result<Option<&str>> {
    if script.len() > LONGEST || script.contains('\0') {
        let text = "A script can have at most 64 KiB of text. Put a longer one into the repository.";
        return Err(Error::invalid("invalid_script", text));
    }
    Ok((!script.trim().is_empty()).then_some(script))
}

/// It has ended, or never ran.
pub(crate) fn ended(tx: &mut Tx<'_>, id: WorkspaceId, setup: Setup, event: &RunnerEvent) -> Result<()> {
    let setup = if event.kind == COMMAND_FAILED {
        Setup { state: SetupState::Failed, failure: Some(event.content()?), ..setup }
    } else {
        let SetupDone { exit, output } = event.content()?;
        let state = if exit == Some(0) { SetupState::Done } else { SetupState::Failed };
        Setup { state, exit, output, ..setup }
    };
    workspaces_setup_store::save_end(tx.connection(), id, &setup)?;
    publish(tx, id, &setup)
}

pub(crate) fn publish(tx: &mut Tx<'_>, id: WorkspaceId, setup: &Setup) -> Result<()> {
    tx.publish(NewEvent::new(format!("workspace:{id}"), None, &WorkspaceEvent::SetupChanged(setup.clone()))?)
}
