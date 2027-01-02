//! Where the work of a workspace begins.

use std::path::Path;

use huxflux_kernel::{Error, Result};
use huxflux_vcs::NewWorkspace;
use serde::{Deserialize, Serialize};

use crate::git_command::{LOCAL, ask, commit, git};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Start {
    /// The branch it started from. When the work is updated with it, the base moves along.
    pub(crate) branch: Option<String>,
    pub(crate) commit: String,
}

/// Earlier work can go on, also if what it was meant for is gone.
pub(crate) async fn start_of(new: &NewWorkspace, is_earlier: bool) -> Result<Start> {
    match find_start(&new.repository, new.base.as_deref()).await {
        Err(_) if is_earlier => find_start(&new.repository, None).await,
        start => start,
    }
}

/// What a workspace with this base begins with.
pub(crate) async fn files_at_start(
    repository: &Path,
    base: Option<&str>,
    most: usize,
) -> Result<Vec<String>> {
    let start = find_start(repository, base).await?;
    let answer = git(repository, &["ls-tree", "-r", "-z", "--name-only", &start.commit], LOCAL).await?;
    let paths = answer.output.split(|byte| *byte == 0).filter(|path| !path.is_empty()).take(most);
    Ok(paths.map(|path| String::from_utf8_lossy(path).into_owned()).collect())
}

pub(crate) async fn find_start(repository: &Path, base: Option<&str>) -> Result<Start> {
    let name = match base {
        Some(base) => base.to_owned(),
        None => main_branch(repository).await?,
    };
    existing(repository, &name).await?.ok_or_else(|| no_start(&name))
}

pub(crate) async fn existing(repository: &Path, name: &str) -> Result<Option<Start>> {
    let (remote, local) = (format!("refs/remotes/origin/{name}"), format!("refs/heads/{name}"));
    let found = (commit(repository, &remote).await?, commit(repository, &local).await?);
    let (branch, commit) = match found {
        (Some(theirs), Some(ours)) => {
            // Local work that isn't pushed is included, but an old local branch is not used.
            let ahead = ask(repository, &["merge-base", "--is-ancestor", &theirs, &ours], LOCAL).await?;
            if ahead.succeeded { (Some(local), ours) } else { (Some(remote), theirs) }
        }
        (Some(theirs), None) => (Some(remote), theirs),
        (None, Some(ours)) => (Some(local), ours),
        (None, None) => {
            // Such as `upstream/main`. It moves along as any other branch does.
            let named = format!("refs/remotes/{name}");
            if let Some(there) = commit(repository, &named).await? {
                (Some(named), there)
            } else {
                let Some(other) = commit(repository, name).await? else { return Ok(None) };
                (None, other)
            }
        }
    };
    Ok(Some(Start { branch, commit }))
}

pub(crate) async fn main_branch(repository: &Path) -> Result<String> {
    for (head, prefix) in [("refs/remotes/origin/HEAD", "refs/remotes/origin/"), ("HEAD", "refs/heads/")] {
        let answer = ask(repository, &["symbolic-ref", "--quiet", head], LOCAL).await?;
        if let Some(name) = answer.text().strip_prefix(prefix) {
            return Ok(name.to_owned());
        }
    }
    Ok("HEAD".into())
}

pub(crate) fn no_start(name: &str) -> Error {
    Error::not_found("base_missing", format!("The repository has no commits on {name}."))
}
