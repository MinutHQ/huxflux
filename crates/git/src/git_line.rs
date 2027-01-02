//! Which branch is checked out, and the files that say so.

use std::{
    io,
    path::{Path, PathBuf},
};

use huxflux_kernel::{Error, Result};
use huxflux_vcs::CurrentLine;
use tokio::fs;

use crate::git_command::{LOCAL, ask, failed, git};

/// While one of these is there, a rebase has left the branch and comes back to it later.
const REBASED: [&str; 2] = ["rebase-merge/head-name", "rebase-apply/head-name"];

pub(crate) async fn current_line(folder: &Path) -> Result<CurrentLine> {
    if let Some(name) = checked_out(folder).await? {
        return Ok(CurrentLine { name: Some(name), operation: None });
    }
    if let Some(name) = rebased(&own_files(folder).await?).await? {
        return Ok(CurrentLine { name: Some(name), operation: Some("rebase".into()) });
    }
    // A rebase may have ended between the two.
    Ok(CurrentLine { name: checked_out(folder).await?, operation: None })
}

pub(crate) async fn line_files(folder: &Path) -> Result<Vec<PathBuf>> {
    let own = own_files(folder).await?;
    // The last one replaces `HEAD` in repositories with Git's newer storage format.
    let names = ["HEAD"].into_iter().chain(REBASED).chain(["reftable/tables.list"]);
    Ok(names.map(|name| own.join(name)).collect())
}

/// A worktree has a folder of its own for this, inside the repository.
pub(crate) async fn own_files(folder: &Path) -> Result<PathBuf> {
    Ok(git(folder, &["rev-parse", "--absolute-git-dir"], LOCAL).await?.text().into())
}

pub(crate) async fn checked_out(folder: &Path) -> Result<Option<String>> {
    let answer = ask(folder, &["symbolic-ref", "--quiet", "HEAD"], LOCAL).await?;
    match (answer.succeeded, answer.problem.is_empty()) {
        (true, _) => Ok(Some(short(&answer.text()))),
        // This is how it says that no branch is checked out.
        (false, true) => Ok(None),
        (false, false) => Err(failed(&answer)),
    }
}

async fn rebased(own: &Path) -> Result<Option<String>> {
    for name in REBASED {
        match fs::read_to_string(own.join(name)).await {
            // Without a branch, it says "detached HEAD".
            Ok(head) if head.starts_with("refs/heads/") => return Ok(Some(short(head.trim_end()))),
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(Error::from(error)),
            _ => {}
        }
    }
    Ok(None)
}

fn short(branch: &str) -> String {
    branch.strip_prefix("refs/heads/").unwrap_or(branch).to_owned()
}
