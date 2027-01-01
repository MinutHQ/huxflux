use std::path::Path;

use huxflux_kernel::{Error, Result};
use huxflux_vcs::{Merge, Merged, Revision, Workspace};

use crate::{
    git_command::{COPY_FILES, LOCAL, ask, commit, failed, git, worktree},
    git_starts::find_start,
    git_workspace::{check_name, repository, state},
};

/// How often to start over when someone else moves the branch at the same moment.
const ATTEMPTS: usize = 3;

/// Merges without any folder, so the only step that others see is moving the branch at the end.
pub(crate) async fn merge(workspace: &Workspace, merge: &Merge) -> Result<Merged> {
    let folder = &workspace.folder;
    let work = work(workspace, merge.revision.as_ref()).await?;
    let branch = check_name(folder, &merge.into).await?;
    let mut problem = None;
    for _ in 0..ATTEMPTS {
        let old = commit(folder, &branch).await?;
        let current = match (&old, &merge.start) {
            (Some(old), _) => old.clone(),
            (None, Some(start)) => find_start(&repository(workspace).await?, Some(start)).await?.commit,
            (None, None) => {
                return Err(Error::not_found("line_missing", format!("There is no branch {}.", merge.into)));
            }
        };
        let new = if is_within(folder, &work, &current).await? {
            current
        } else if is_within(folder, &current, &work).await? {
            work.clone()
        } else {
            match combine(folder, &current, &work, &merge.message).await? {
                Ok(new) => new,
                Err(paths) => return Ok(Merged::Conflicts(paths)),
            }
        };
        let done = Merged::Done { work: Revision(work.clone()), result: Revision(new.clone()) };
        if old.as_ref() == Some(&new) {
            return Ok(done);
        }
        refuse_if_open(folder, &branch, &merge.into).await?;
        // Empty means that it must not exist yet.
        let old = old.unwrap_or_default();
        let answer = ask(folder, &["update-ref", "-m", "huxflux: merge", &branch, &new, &old], LOCAL).await?;
        if answer.succeeded {
            return Ok(done);
        }
        problem = Some(failed(&answer));
    }
    Err(problem.unwrap_or_else(|| Error::conflict("line_moved", "The branch keeps changing.")))
}

async fn work(workspace: &Workspace, wanted: Option<&Revision>) -> Result<String> {
    let state = state(workspace).await?;
    let Some(Revision(wanted)) = wanted else {
        if state.clean {
            return Ok(state.revision.0);
        }
        let text = "The workspace has changes that aren't committed, so they would be left out.";
        return Err(Error::conflict("unsaved_changes", text));
    };
    let is_commit = wanted.len() >= 40 && wanted.chars().all(|c| c.is_ascii_hexdigit());
    if is_commit && is_within(&workspace.folder, wanted, &state.revision.0).await? {
        return Ok(wanted.clone());
    }
    Err(Error::not_found("unknown_revision", "That commit is not part of the work in this workspace."))
}

/// Does `newer` have everything that `older` has?
pub(crate) async fn is_within(folder: &Path, older: &str, newer: &str) -> Result<bool> {
    Ok(ask(folder, &["merge-base", "--is-ancestor", older, newer], LOCAL).await?.succeeded)
}

/// The new commit, or the paths that need a decision.
pub(crate) async fn combine(
    folder: &Path,
    current: &str,
    work: &str,
    message: &str,
) -> Result<Result<String, Vec<String>>> {
    let tree = match combined_files(folder, current, work).await? {
        Ok(tree) => tree,
        Err(paths) => return Ok(Err(paths)),
    };
    let mut save = author(folder).await?;
    save.extend(["commit-tree", &tree, "-p", current, "-p", work, "-m", message].map(ToOwned::to_owned));
    Ok(Ok(git(folder, &save, LOCAL).await?.text()))
}

/// The tree with the work of both, or the paths that need a decision.
pub(crate) async fn combined_files(
    folder: &Path,
    current: &str,
    work: &str,
) -> Result<Result<String, Vec<String>>> {
    let arguments = [
        "merge-tree",
        "--write-tree",
        "--name-only",
        "--no-messages",
        "-z",
        "--end-of-options",
        current,
        work,
    ];
    let answer = ask(folder, &arguments, COPY_FILES).await?;
    let output = String::from_utf8_lossy(&answer.output);
    let mut parts = output.split_terminator('\0');
    // When it couldn't even start, there is no output.
    let tree = parts.next().ok_or_else(|| failed(&answer))?;
    if answer.succeeded {
        return Ok(Ok(tree.to_owned()));
    }
    let mut paths: Vec<String> = parts.map(ToOwned::to_owned).collect();
    paths.sort_unstable();
    paths.dedup();
    Ok(Err(paths))
}

/// Git refuses to commit for someone without a name, and a server often has none.
pub(crate) async fn author(folder: &Path) -> Result<Vec<String>> {
    let mut options = Vec::new();
    for (setting, own) in [("user.name", "Huxflux"), ("user.email", "huxflux@localhost")] {
        if ask(folder, &["config", "--get", setting], LOCAL).await?.text().is_empty() {
            options.extend(["-c".to_owned(), format!("{setting}={own}")]);
        }
    }
    Ok(options)
}

/// Moving a branch under an open folder would make its files look changed.
async fn refuse_if_open(folder: &Path, branch: &str, name: &str) -> Result<()> {
    let list = worktree(folder, &["list", "--porcelain", "-z"]).await?;
    let list_text = String::from_utf8_lossy(&list.output);
    let (entry, mut place) = (format!("branch {branch}"), "");
    for line in list_text.split('\0') {
        if let Some(folder) = line.strip_prefix("worktree ") {
            place = folder;
        } else if line == entry {
            let text = format!("{name} is open in {place}. Switch that folder to another branch first.");
            return Err(Error::conflict("line_open", text));
        }
    }
    Ok(())
}
