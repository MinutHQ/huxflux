//! Which repository a folder belongs to.

use std::path::{Path, PathBuf};

use huxflux_kernel::Result;
use huxflux_vcs::Home;
use tokio::fs;

use crate::{
    git_branches::branches,
    git_command::{LOCAL, ask, git},
    git_line::current_line,
    git_published::remotes,
};

pub(crate) async fn home(folder: &Path) -> Result<Option<Home>> {
    if !fs::metadata(folder).await.is_ok_and(|found| found.is_dir()) {
        return Ok(None);
    }
    let answer = ask(folder, &["rev-parse", "--show-toplevel"], LOCAL).await?;
    // Also if Git refuses to read it, such as one of another user.
    if !answer.succeeded {
        return Ok(None);
    }
    let top = PathBuf::from(answer.text());
    let folders = git(&top, &["worktree", "list", "--porcelain", "-z"], LOCAL).await?.text();
    let first = folders.split('\0').next().and_then(|line| line.strip_prefix("worktree "));
    let repository = match first.map(PathBuf::from) {
        Some(first) if fs::try_exists(first.join(".git")).await? => first,
        // Worktrees of a repository that has no files of its own.
        _ => top.clone(),
    };
    let remotes = remotes(&top).await?;
    let remote = remotes.iter().find(|remote| remote.name == "origin").or(remotes.first());
    let line = current_line(&top).await?.name;
    let is_main_line = match &line {
        Some(line) => branches(&repository).await?.iter().any(|one| one.is_main && one.name == *line),
        None => false,
    };
    Ok(Some(Home {
        top,
        repository,
        address: remote.map(|remote| remote.address.clone()),
        line,
        is_main_line,
    }))
}
