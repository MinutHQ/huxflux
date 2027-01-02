//! Copies of a workspace's files, so that the user can go back to an earlier moment.

use std::time::Duration;

use huxflux_kernel::{Result, WorkspaceId};
use huxflux_protocol::RestoreFiles;
use huxflux_vcs::Capability;
use tokio::time::timeout;

use crate::{runner_commands::Tools, runner_lines::Followed, runner_workspaces::Workspaces};

/// A turn starts without a copy if making one takes longer.
const PATIENCE: Duration = Duration::from_secs(20);

/// Whether there is a copy now. A turn doesn't fail for want of one.
pub(crate) async fn save(tools: &Tools, workspace: WorkspaceId, name: &str) -> bool {
    let save = async {
        let Followed { system, workspace, .. } = tools.open(workspace).await?;
        if system.can(Capability::Save) {
            system.save(&workspace, name).await.map(|()| true)
        } else {
            Ok(false)
        }
    };
    let saved = timeout(PATIENCE, save).await;
    if let Ok(Err(error)) = &saved {
        tracing::warn!(%error, "could not keep a copy of the files");
    }
    matches!(saved, Ok(Ok(true)))
}

impl Workspaces {
    pub(crate) async fn restore(&self, restore: &RestoreFiles) -> Result<()> {
        let Followed { system, workspace, .. } = self.tools.open(restore.workspace).await?;
        let _turn = self.changing_lines.lock().await;
        system.restore(&workspace, &restore.saved, &restore.keep_as).await
    }
}
