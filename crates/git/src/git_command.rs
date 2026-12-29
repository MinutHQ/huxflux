use std::{ffi::OsStr, io, path::Path, process::Stdio, time::Duration};

use huxflux_kernel::{Error, ErrorKind, Result};
use tokio::{process::Command, time::timeout};

pub(crate) const LOCAL: Duration = Duration::from_secs(60);
pub(crate) const COPY_FILES: Duration = Duration::from_secs(600);
pub(crate) const NETWORK: Duration = Duration::from_secs(1800);

/// If the runner was started from a Git hook, these would point Git to another repository.
const INHERITED: [&str; 7] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_PREFIX",
];

pub(crate) struct Answer {
    pub(crate) succeeded: bool,
    pub(crate) output: Vec<u8>,
    /// The last line that Git printed about a problem.
    pub(crate) problem: String,
}

impl Answer {
    pub(crate) fn text(&self) -> String {
        String::from_utf8_lossy(&self.output).trim_end_matches('\n').to_owned()
    }
}

/// For commands whose failure means something. Use `git` if it doesn't.
pub(crate) async fn ask<A: AsRef<OsStr>>(folder: &Path, arguments: &[A], limit: Duration) -> Result<Answer> {
    let mut command = Command::new("git");
    command
        .arg("--literal-pathspecs")
        .arg("-C")
        .arg(folder)
        .args(arguments)
        .env("LC_ALL", "C")
        .env("GIT_TERMINAL_PROMPT", "0")
        // Reading must never make a command of the agent fail because the index is locked.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null())
        .kill_on_drop(true);
    for name in INHERITED {
        command.env_remove(name);
    }
    let output = timeout(limit, command.output())
        .await
        .map_err(|_| Error::conflict("took_too_long", "Git did not finish in time."))?
        .map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => {
                Error::conflict("git_missing", "Git is not installed on this machine.")
            }
            _ => error.into(),
        })?;
    let problem = String::from_utf8_lossy(&output.stderr);
    let problem = problem.lines().rfind(|line| !line.trim().is_empty()).unwrap_or_default().to_owned();
    Ok(Answer { succeeded: output.status.success(), output: output.stdout, problem })
}

pub(crate) async fn git<A: AsRef<OsStr>>(folder: &Path, arguments: &[A], limit: Duration) -> Result<Answer> {
    let answer = ask(folder, arguments, limit).await?;
    if answer.succeeded { Ok(answer) } else { Err(failed(&answer)) }
}

pub(crate) fn failed(answer: &Answer) -> Error {
    Error::new(ErrorKind::Internal, "git_failed", format!("Git said: {}", answer.problem))
}

/// The commit that a name stands for.
pub(crate) async fn commit(folder: &Path, name: &str) -> Result<Option<String>> {
    let name = format!("{name}^{{commit}}");
    let answer = ask(folder, &["rev-parse", "--verify", "--quiet", "--end-of-options", &name], LOCAL).await?;
    Ok(answer.succeeded.then(|| answer.text()))
}
