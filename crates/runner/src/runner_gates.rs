//! Runs commands that check finished work, and says which work that was.

use std::{
    collections::{HashMap, VecDeque},
    path::Path,
    process::Stdio,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use huxflux_kernel::{Error, Result, WorkspaceId};
use huxflux_protocol::{CommandGate, GateResult, GatesDone, Limits, Unfit};
use huxflux_sandbox::Ready;
use huxflux_vcs::{Capability, State};
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Command,
    time::timeout,
};
use tokio_util::sync::CancellationToken;

use crate::{
    runner_commands::{Tools, lock},
    runner_credentials::readable,
    runner_limits::{Spot, replaced},
    runner_lines::Followed,
};

/// Enough to see why it failed. Agents pay for this text.
const KEPT: usize = 4000;

/// What a program left running can still write after the command has ended.
const LAST_WORDS: Duration = Duration::from_secs(1);

/// One command at a time in each workspace, or two could disturb each other.
#[derive(Default)]
pub(crate) struct Gates(Mutex<HashMap<WorkspaceId, Place>>);

#[derive(Clone, Default)]
struct Place {
    turn: Arc<tokio::sync::Mutex<()>>,
    gone: CancellationToken,
}

impl Gates {
    pub(crate) async fn run(
        &self,
        tools: &Tools,
        place: &Followed,
        gates: &[CommandGate],
        limits: &Limits,
    ) -> Result<GatesDone> {
        let Place { turn, gone } = lock(&self.0).entry(place.id).or_default().clone();
        let check = async {
            let _turn = turn.lock().await;
            check(tools, place, gates, limits).await
        };
        gone.run_until_cancelled(check)
            .await
            .unwrap_or_else(|| Err(Error::conflict("workspace_removed", "The workspace is being removed.")))
    }

    /// Ends what runs there, so that the folder can be removed.
    pub(crate) fn stop(&self, workspace: WorkspaceId) {
        if let Some(place) = lock(&self.0).remove(&workspace) {
            place.gone.cancel();
        }
    }
}

async fn check(tools: &Tools, of: &Followed, gates: &[CommandGate], limits: &Limits) -> Result<GatesDone> {
    let before = saved(of).await?;
    let revision = before.as_ref().map(|state| state.revision.0.clone());
    if before.as_ref().is_some_and(|state| !state.clean) {
        return Ok(GatesDone { revision, unfit: Some(Unfit::Unsaved), results: Vec::new() });
    }
    let mut results = Vec::new();
    for gate in gates {
        let result = run_limited(tools, of, gate, limits).await?;
        let passed = result.passed;
        results.push(result);
        if !passed {
            break;
        }
    }
    let what = |state: Option<State>| state.map(|state| (state.revision, state.clean));
    let unfit = (what(saved(of).await?) != what(before)).then_some(Unfit::Changed);
    Ok(GatesDone { revision, unfit, results })
}

/// Ends with everything that it started when this is dropped.
pub(crate) async fn run_limited(
    tools: &Tools,
    of: &Followed,
    gate: &CommandGate,
    limits: &Limits,
) -> Result<GateResult> {
    let place = Spot {
        name: &of.id.to_string(),
        folder: &of.workspace.folder,
        notes: Some(of.workspace.notes.clone()),
        more_folders: Vec::new(),
    };
    // Kept until the command has ended.
    let limited = tools.limit_command(limits, place, &gate.command).await?;
    let mut command = limited.as_ref().map_or_else(|| shell(&gate.command), started);
    command.envs(&readable(&tools.setup, limits).await?);
    let result = run(command, &of.workspace.folder, gate).await?;
    limited.as_ref().and_then(Ready::replaced).map_or(Ok(result), |path| Err(replaced(&path)))
}

/// Nothing if this folder keeps no revisions.
async fn saved(place: &Followed) -> Result<Option<State>> {
    if place.system.can(Capability::Lines) {
        place.system.state(&place.workspace).await.map(Some)
    } else {
        Ok(None)
    }
}

async fn run(mut command: Command, folder: &Path, gate: &CommandGate) -> Result<GateResult> {
    command.current_dir(folder).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.kill_on_drop(true).spawn()?;
    let group = Group(child.id());
    let kept = Arc::new(Mutex::new(VecDeque::new()));
    let (output, problems) = (child.stdout.take(), child.stderr.take());
    let mut reading = tokio::spawn({
        let kept = Arc::clone(&kept);
        async move { tokio::join!(read(output, &kept), read(problems, &kept)) }
    });
    let status = timeout(Duration::from_secs(gate.seconds.into()), child.wait()).await;
    // Also ends what the command left running, which would keep the output open.
    drop(group);
    if timeout(LAST_WORDS, &mut reading).await.is_err() {
        reading.abort();
    }
    let (exit, timed_out) = match status {
        Ok(status) => (status?.code(), false),
        Err(_) => (None, true),
    };
    let output = kept.lock().unwrap_or_else(PoisonError::into_inner).drain(..).collect::<Vec<u8>>();
    let output = String::from_utf8_lossy(&output).trim().to_owned();
    Ok(GateResult { name: gate.name.clone(), passed: exit == Some(0), exit, timed_out, output })
}

async fn read(source: Option<impl AsyncRead + Unpin>, kept: &Mutex<VecDeque<u8>>) {
    let Some(mut source) = source else { return };
    let mut part = vec![0; KEPT];
    while let Ok(size @ 1..) = source.read(&mut part).await {
        let mut kept = lock(kept);
        kept.extend(part.iter().take(size));
        let too_much = kept.len().saturating_sub(KEPT);
        kept.drain(..too_much);
    }
}

fn started(ready: &Ready) -> Command {
    let mut command = Command::new(&ready.program);
    command.args(&ready.arguments).env_clear().envs(&ready.environment);
    #[cfg(unix)]
    command.process_group(0);
    command
}

#[cfg(unix)]
fn shell(command: &str) -> Command {
    let mut shell = Command::new("sh");
    shell.args(["-c", command]).process_group(0);
    shell
}

#[cfg(not(unix))]
fn shell(command: &str) -> Command {
    let mut shell = Command::new("cmd");
    shell.args(["/C", command]);
    shell
}

/// A command and everything it started, which ends when this is dropped.
struct Group(Option<u32>);

impl Drop for Group {
    fn drop(&mut self) {
        #[cfg(unix)]
        if let Some(id) = self.0.and_then(|id| rustix::process::Pid::from_raw(id.cast_signed())) {
            // Fails if everything has ended already.
            rustix::process::kill_process_group(id, rustix::process::Signal::KILL).ok();
        }
    }
}
