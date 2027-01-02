use std::{
    ffi::{OsStr, OsString},
    io,
    path::Path,
    process::{Output, Stdio},
    time::Duration,
};

use huxflux_kernel::{Error, ErrorKind, Result};
use tokio::{
    io::AsyncWriteExt,
    process::Command,
    time::{sleep, timeout},
};

pub(crate) const LOCAL: Duration = Duration::from_mins(1);
pub(crate) const COPY_FILES: Duration = Duration::from_mins(10);
pub(crate) const NETWORK: Duration = Duration::from_mins(30);
/// The other program needs far less than a millisecond, unless it has crashed there.
pub(crate) const ATTEMPTS: u32 = 20;
pub(crate) const BETWEEN_ATTEMPTS: Duration = Duration::from_millis(50);

/// If the runner was started from a Git hook, these would point Git to another repository.
pub(crate) const INHERITED: [&str; 7] = [
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_COMMON_DIR",
    "GIT_OBJECT_DIRECTORY",
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_PREFIX",
];

/// An agent can write the folders that these may lead to, and then Git would run its programs outside of its limits.
/// With `IGNORE_NESTED`, Git also leaves the settings of repositories inside this one alone.
const RUN_NOTHING: [&str; 4] = ["-c", "core.hooksPath=/dev/null", "-c", "core.fsmonitor=false"];
pub(crate) const IGNORE_NESTED: &str = "--ignore-submodules=dirty";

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
    ask_with(folder, arguments, Vec::new(), &[], limit).await
}

/// `input` can be longer than a command line may be. The commands that read it can't take every path literally,
/// so start each one with `./`.
pub(crate) async fn ask_about<A: AsRef<OsStr>>(
    folder: &Path,
    arguments: &[A],
    input: Vec<u8>,
    limit: Duration,
) -> Result<Answer> {
    ask_with(folder, arguments, input, &[], limit).await
}

/// `variables` can point Git to another index or place for objects.
pub(crate) async fn ask_with<A: AsRef<OsStr>>(
    folder: &Path,
    arguments: &[A],
    input: Vec<u8>,
    variables: &[(&str, OsString)],
    limit: Duration,
) -> Result<Answer> {
    let mut command = Command::new("git");
    command
        .args(RUN_NOTHING)
        .arg("-C")
        .arg(folder)
        .args(arguments)
        .env("LC_ALL", "C")
        .env("GIT_LITERAL_PATHSPECS", if input.is_empty() { "1" } else { "0" })
        .env("GIT_TERMINAL_PROMPT", "0")
        // Reading must never make a command of the agent fail because the index is locked.
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(if input.is_empty() { Stdio::null() } else { Stdio::piped() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    for name in INHERITED {
        command.env_remove(name);
    }
    command.envs(variables.iter().map(|(name, value)| (name, value)));
    let output = timeout(limit, run(command, input))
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

async fn run(mut command: Command, input: Vec<u8>) -> io::Result<Output> {
    let mut program = command.spawn()?;
    let stdin = program.stdin.take();
    let write = async {
        if let Some(mut stdin) = stdin {
            // Fails if the program ended early, and then its answer says why.
            stdin.write_all(&input).await.ok();
        }
    };
    tokio::join!(write, program.wait_with_output()).1
}

pub(crate) async fn git<A: AsRef<OsStr>>(folder: &Path, arguments: &[A], limit: Duration) -> Result<Answer> {
    let answer = ask(folder, arguments, limit).await?;
    if answer.succeeded { Ok(answer) } else { Err(failed(&answer)) }
}

/// Git can't list the workspaces of a repository in the moment in which another program adds one to it. That can
/// be an agent, so no lock of ours prevents it.
pub(crate) fn met_another(answer: &Answer) -> bool {
    !answer.succeeded && answer.problem.contains("failed to read ") && answer.problem.contains("/worktrees/")
}

/// For commands that list or remove workspaces. They have changed nothing if they met another program.
pub(crate) async fn worktree(folder: &Path, arguments: &[&str]) -> Result<Answer> {
    let arguments = [&["worktree"], arguments].concat();
    let mut left = ATTEMPTS;
    loop {
        let answer = ask(folder, &arguments, LOCAL).await?;
        left -= 1;
        if !met_another(&answer) || left == 0 {
            return if answer.succeeded { Ok(answer) } else { Err(failed(&answer)) };
        }
        sleep(BETWEEN_ATTEMPTS).await;
    }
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
