//! Commits for the user, after the checks that the repository wants.

use std::{collections::HashMap, sync::Mutex};

use huxflux_kernel::{Error, Result, WorkspaceId};
use huxflux_protocol::{CommandGate, CommitWork, CommittedWork};
use tokio_util::sync::CancellationToken;

use crate::{
    runner_commands::{Tools, lock},
    runner_gates::run_limited,
    runner_lines::Followed,
};

/// One at a time in each workspace.
#[derive(Default)]
pub(crate) struct Commits(Mutex<HashMap<WorkspaceId, CancellationToken>>);

impl Commits {
    pub(crate) async fn commit(
        &self,
        tools: &Tools,
        place: &Followed,
        work: CommitWork,
    ) -> Result<CommittedWork> {
        let running = self.begin(place.id)?;
        let Followed { system, workspace, .. } = place;
        let checks = system.prepare_commit(workspace).await?.filter(|_| !work.without_checks);
        if let Some(command) = checks {
            running.stopped.run_until_cancelled(check(tools, place, command, &work)).await.unwrap_or_else(
                || {
                    Err(Error::conflict(
                        "checks_stopped",
                        "The checks were stopped, so nothing was committed.",
                    ))
                },
            )?;
        }
        Ok(CommittedWork { commit: system.commit_prepared(workspace, &work.message).await?.0 })
    }

    /// Ends the checks that run there, if any.
    pub(crate) fn stop(&self, workspace: WorkspaceId) {
        if let Some(stopped) = lock(&self.0).get(&workspace) {
            stopped.cancel();
        }
    }

    fn begin(&self, workspace: WorkspaceId) -> Result<Running<'_>> {
        let mut all = lock(&self.0);
        if all.contains_key(&workspace) {
            let text = "A commit is running here already. Wait until it is done, or stop its checks.";
            return Err(Error::conflict("commit_running", text));
        }
        let stopped = CancellationToken::new();
        all.insert(workspace, stopped.clone());
        Ok(Running { all: self, workspace, stopped })
    }
}

struct Running<'a> {
    all: &'a Commits,
    workspace: WorkspaceId,
    stopped: CancellationToken,
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        lock(&self.all.0).remove(&self.workspace);
    }
}

async fn check(tools: &Tools, place: &Followed, command: String, work: &CommitWork) -> Result<()> {
    let checks = CommandGate { name: "checks".into(), command, seconds: work.seconds };
    let result = run_limited(tools, place, &checks, &work.limits).await?;
    let (code, what) = match (result.passed, result.timed_out) {
        (true, _) => return Ok(()),
        (_, true) => ("checks_took_too_long", "didn't finish in time"),
        _ => ("checks_failed", "failed"),
    };
    let said = if result.output.is_empty() { "They printed nothing." } else { &result.output };
    let text = format!("The repository's checks {what}, so nothing was committed.\n{said}");
    Err(Error::conflict(code, text))
}
