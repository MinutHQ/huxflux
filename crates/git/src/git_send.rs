//! What the user does with finished work from an app: commit all of it, and push it.

use std::{path::Path, time::Duration};

use huxflux_kernel::{Error, Result};
use huxflux_vcs::{Published, Revision, Workspace};

use crate::{
    git_command::{Answer, IGNORE_NESTED, LOCAL, ask, commit, git},
    git_line::current_line,
    git_merge::is_within,
    git_published::{Remote, remotes, without_password},
    git_stage::stage,
    git_workspace::{Rewritten, rewritten},
};

/// Someone waits for it.
const PUSH: Duration = Duration::from_mins(2);

pub(crate) async fn prepare(folder: &Path) -> Result<()> {
    check_finished(folder).await?;
    stage(folder, &[], None, LOCAL).await?;
    check_new(folder).await
}

/// What is in the index now, because checks may have added something to it.
pub(crate) async fn commit_staged(folder: &Path, message: &str) -> Result<Revision> {
    check_finished(folder).await?;
    check_new(folder).await?;
    let done = ask(folder, &["commit", "--quiet", "--message", message], LOCAL).await?;
    if !done.succeeded {
        let text = format!("Git could not commit. {}", without_passwords(&done.problem));
        return Err(Error::conflict("commit_failed", text));
    }
    Ok(Revision(git(folder, &["rev-parse", "HEAD"], LOCAL).await?.text()))
}

pub(crate) async fn check_finished(folder: &Path) -> Result<()> {
    if let Some(operation) = current_line(folder).await?.operation {
        let text = format!("A {operation} isn't finished here. Finish it or cancel it first.");
        return Err(Error::conflict("operation_unfinished", text));
    }
    // Adding a file would mark its conflict as solved, with both versions still in it.
    if !git(folder, &["ls-files", "--unmerged"], LOCAL).await?.output.is_empty() {
        return Err(Error::conflict("conflicts", "Some files still have conflicts. Solve them first."));
    }
    Ok(())
}

async fn check_new(folder: &Path) -> Result<()> {
    if ask(folder, &["diff", "--cached", "--quiet", IGNORE_NESTED], LOCAL).await?.succeeded {
        return Err(Error::conflict("nothing_to_commit", "Everything is committed already."));
    }
    Ok(())
}

/// Never replaces what others have pushed.
pub(crate) async fn push(workspace: &Workspace) -> Result<Published> {
    let folder = &workspace.folder;
    let line = current_line(folder).await?;
    let Some(name) = line.name.filter(|_| line.operation.is_none()) else {
        let text = "The work isn't on a branch now, so there is nothing to push it to.";
        return Err(Error::conflict("no_line", text));
    };
    let remote = remote_to_push_to(folder).await?;
    let revision = git(folder, &["rev-parse", "HEAD"], LOCAL).await?.text();
    let what = format!("{revision}:refs/heads/{name}");
    let push = ["push", "--porcelain", "--recurse-submodules=no"];
    let mut answer = ask(folder, &[&push[..], &[&remote.name, &what]].concat(), PUSH).await?;
    if is_behind(&answer)
        && let Some(old) = replaceable(workspace, &remote, &name, &revision).await?
    {
        // Fails if someone has pushed since.
        let only_that = format!("--force-with-lease=refs/heads/{name}:{old}");
        answer = ask(folder, &[&push[..], &[&only_that, &remote.name, &what]].concat(), PUSH).await?;
    }
    if answer.succeeded {
        let address = remote.address.clone();
        return Ok(Published { address, line: Some(name), revisions: vec![Revision(revision)] });
    }
    Err(refused(&answer))
}

/// What the remote has of this branch, if all of it was written anew into `revision`.
async fn replaceable(
    workspace: &Workspace,
    remote: &Remote,
    name: &str,
    revision: &str,
) -> Result<Option<String>> {
    let folder = &workspace.folder;
    let there = commit(folder, &format!("refs/remotes/{}/{name}", remote.name)).await?;
    let (Some(there), Some(Rewritten { old, new })) = (there, rewritten(workspace).await?) else {
        return Ok(None);
    };
    if !is_within(folder, &new, revision).await? {
        return Ok(None);
    }
    for old in old {
        if is_within(folder, &there, &old).await? {
            return Ok(Some(there));
        }
    }
    Ok(None)
}

async fn remote_to_push_to(folder: &Path) -> Result<Remote> {
    let mut remotes = remotes(folder).await?;
    let origin = remotes.iter().position(|remote| remote.name == "origin");
    let Some(at) = origin.or((remotes.len() == 1).then_some(0)) else {
        return Err(Error::conflict("no_address", "This repository has no remote called origin to push to."));
    };
    Ok(remotes.swap_remove(at))
}

fn reason(answer: &Answer) -> String {
    let output = answer.text();
    output.lines().find(|line| line.starts_with('!')).unwrap_or_default().to_owned()
}

fn is_behind(answer: &Answer) -> bool {
    !answer.succeeded && reason(answer).contains("[rejected]")
}

fn refused(answer: &Answer) -> Error {
    let reason = reason(answer);
    if is_behind(answer) {
        let text = "This branch has commits elsewhere that aren't here. Get those first, then push again.";
        return Error::conflict("behind", text);
    }
    let said =
        if reason.is_empty() { answer.problem.as_str() } else { reason.trim_start_matches('!').trim() };
    Error::conflict("push_failed", format!("Git could not push. {}", without_passwords(said)))
}

/// Git shows addresses as they are written in its settings.
fn without_passwords(text: &str) -> String {
    let words =
        text.split(' ').map(|word| if word.contains("://") { without_password(word) } else { word.into() });
    words.collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_problem_never_shows_a_password() {
        let text = "fatal: unable to access 'https://me:s3cret@example.com/a.git/': no";
        assert_eq!(without_passwords(text), "fatal: unable to access 'https://example.com/a.git/': no");
        assert_eq!(without_passwords("ask me@example.com"), "ask me@example.com");
    }
}
