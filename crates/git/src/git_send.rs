//! What the user does with finished work from an app: commit all of it, and push it.

use std::{path::Path, time::Duration};

use huxflux_kernel::{Error, Result};
use huxflux_vcs::{Published, Revision, Workspace};

use crate::{
    git_command::{Answer, LOCAL, ask, git},
    git_line::current_line,
    git_published::{remotes, without_password},
};

/// Someone waits for it.
const PUSH: Duration = Duration::from_mins(2);

pub(crate) async fn commit(Workspace { folder, .. }: &Workspace, message: &str) -> Result<Revision> {
    if let Some(operation) = current_line(folder).await?.operation {
        let text = format!("A {operation} isn't finished here. Finish it or cancel it first.");
        return Err(Error::conflict("operation_unfinished", text));
    }
    // Adding a file would mark its conflict as solved, with both versions still in it.
    if !git(folder, &["ls-files", "--unmerged"], LOCAL).await?.output.is_empty() {
        return Err(Error::conflict("conflicts", "Some files still have conflicts. Solve them first."));
    }
    let failed = |answer: &Answer| {
        let text = format!("Git could not commit. {}", without_passwords(&answer.problem));
        Error::conflict("commit_failed", text)
    };
    let added = ask(folder, &["add", "--all"], LOCAL).await?;
    if !added.succeeded {
        return Err(failed(&added));
    }
    if ask(folder, &["diff", "--cached", "--quiet"], LOCAL).await?.succeeded {
        return Err(Error::conflict("nothing_to_commit", "Everything is committed already."));
    }
    let done = ask(folder, &["commit", "--quiet", "--message", message], LOCAL).await?;
    if !done.succeeded {
        return Err(failed(&done));
    }
    Ok(Revision(git(folder, &["rev-parse", "HEAD"], LOCAL).await?.text()))
}

/// Never replaces what others have pushed.
pub(crate) async fn push(Workspace { folder, .. }: &Workspace) -> Result<Published> {
    let line = current_line(folder).await?;
    let Some(name) = line.name.filter(|_| line.operation.is_none()) else {
        let text = "The work isn't on a branch now, so there is nothing to push it to.";
        return Err(Error::conflict("no_line", text));
    };
    let remotes = remotes(folder).await?;
    let origin = remotes.iter().find(|remote| remote.name == "origin");
    let Some(remote) = origin.or(if let [only] = remotes.as_slice() { Some(only) } else { None }) else {
        return Err(Error::conflict("no_address", "This repository has no remote called origin to push to."));
    };
    let revision = git(folder, &["rev-parse", "HEAD"], LOCAL).await?.text();
    let what = format!("{revision}:refs/heads/{name}");
    let answer = ask(folder, &["push", "--porcelain", &remote.name, &what], PUSH).await?;
    if answer.succeeded {
        let address = remote.address.clone();
        return Ok(Published { address, line: Some(name), revisions: vec![Revision(revision)] });
    }
    Err(refused(&answer))
}

fn refused(answer: &Answer) -> Error {
    let output = answer.text();
    let reason = output.lines().find(|line| line.starts_with('!')).unwrap_or_default();
    if reason.contains("[rejected]") {
        let text = "This branch has commits elsewhere that aren't here. Get those first, then push again.";
        return Error::conflict("behind", text);
    }
    let said = if reason.is_empty() { answer.problem.as_str() } else { reason.trim_start_matches('!').trim() };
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
