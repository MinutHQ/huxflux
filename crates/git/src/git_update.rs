//! Brings the newest work of the branch where a workspace began into it.

use std::{ffi::OsString, path::Path, time::Duration};

use huxflux_kernel::{Error, Result};
use huxflux_vcs::{Revision, State, UpdateWith, UpdatedWork, VersionControl, Workspace};
use tokio::time::timeout;

use crate::{
    git_command::{COPY_FILES, LOCAL, ask_with, commit, failed, git},
    git_line::checked_out,
    git_merge::{author, combine, combined_files, is_within},
    git_send::check_finished,
    git_starts::{existing, no_start},
    git_system::Git,
    git_workspace::{Rewritten, repository, rewritten, save_rewritten, save_start, started_from, state},
};

/// Someone waits for it.
const FETCH: Duration = Duration::from_mins(2);
/// Each takes some hundredths of a second.
const MOST_COMMITS: usize = 300;
/// Older ones were replaced elsewhere long ago, or never will be.
const MOST_REWRITES: usize = 20;
/// Git's log of the branch then shows new work of this workspace, and not only an opened commit.
const IN_LOG: (&str, &str) = ("GIT_REFLOG_ACTION", "huxflux update");

pub(crate) async fn update(system: &Git, workspace: &Workspace, with: UpdateWith) -> Result<UpdatedWork> {
    let folder = &workspace.folder;
    check_finished(folder).await?;
    let old = saved(workspace).await?;
    let base = started_from(workspace).await?.ok_or_else(|| {
        let text = "This work didn't start from a branch, so there is nothing to update it with.";
        Error::conflict("no_base", text)
    })?;
    let base = ["refs/heads/", "refs/remotes/origin/", "refs/remotes/"]
        .iter()
        .find_map(|prefix| base.strip_prefix(prefix))
        .unwrap_or(&base);
    let repository = repository(workspace).await?;
    timeout(FETCH, system.fetch(&repository, Some(base)))
        .await
        .map_err(|_| Error::conflict("took_too_long", "Getting the newest work took too long."))??;
    let start = existing(&repository, base).await?.ok_or_else(|| no_start(base))?;
    let newest = start.commit.clone();
    if is_within(folder, &newest, &old).await? {
        save_start(workspace, start).await?;
        return Ok(UpdatedWork::UpToDate { commit: old });
    }
    let is_all_new = is_within(folder, &old, &newest).await?;
    let made = if is_all_new {
        Ok(newest)
    } else {
        check_shared(folder, &old, &newest).await?;
        match with {
            UpdateWith::Merge => {
                let line = checked_out(folder).await?.map(|line| format!(" into {line}")).unwrap_or_default();
                combine(folder, &old, &newest, &format!("Merge {base}{line}")).await?
            }
            UpdateWith::Rebase => replay(folder, &newest, &old).await?,
        }
    };
    let new = match made {
        Ok(new) => new,
        Err(paths) => return Ok(UpdatedWork::Conflicts { paths }),
    };
    save_start(workspace, start).await?;
    if with == UpdateWith::Rebase && !is_all_new {
        note_rewritten(workspace, &old, &new).await?;
    }
    go_to(folder, &old, &new, !is_all_new).await?;
    Ok(UpdatedWork::Updated { commit: new })
}

async fn saved(workspace: &Workspace) -> Result<String> {
    let State { revision: Revision(revision), clean, .. } = state(workspace).await?;
    if clean {
        return Ok(revision);
    }
    let text = "The workspace has changes that aren't committed. Commit them first.";
    Err(Error::conflict("unsaved_changes", text))
}

async fn check_shared(folder: &Path, old: &str, newest: &str) -> Result<()> {
    if ask_with(folder, &["merge-base", old, newest], Vec::new(), &[], LOCAL).await?.succeeded {
        return Ok(());
    }
    let text = "The work here and the branch where it began no longer have any commit in common.";
    Err(Error::conflict("nothing_in_common", text))
}

/// Makes each commit that only `old` has again after `newest`. Touches no folder and no branch.
async fn replay(folder: &Path, newest: &str, old: &str) -> Result<Result<String, Vec<String>>> {
    let list = [
        "rev-list",
        "--reverse",
        "--topo-order",
        "--no-merges",
        "--right-only",
        "--cherry-pick",
        &format!("{newest}...{old}"),
    ];
    let list = git(folder, &list, COPY_FILES).await?.text();
    if list.lines().count() > MOST_COMMITS {
        let text = format!("There are more than {MOST_COMMITS} commits to make again. Merge instead.");
        return Err(Error::conflict("too_many_commits", text));
    }
    let author = author(folder).await?;
    let mut current = newest.to_owned();
    for commit in list.lines() {
        match again(folder, &author, commit, &current).await? {
            Ok(new) => current = new,
            Err(paths) => return Ok(Err(paths)),
        }
    }
    Ok(Ok(current))
}

/// What `commit` changed, on top of `current`. That is `current` itself if it has the change already.
async fn again(
    folder: &Path,
    author: &[String],
    commit: &str,
    current: &str,
) -> Result<Result<String, Vec<String>>> {
    let format = "--format=%an%x00%ae%x00%ad%x00%B";
    let show = ["show", "--no-patch", "--no-show-signature", "--date=raw", format, commit];
    let shown = git(folder, &show, LOCAL).await?.text();
    let [name, email, date, message] = shown.splitn(4, '\0').collect::<Vec<_>>()[..] else {
        return Err(Error::conflict("git_failed", "Git described a commit in an unknown way."));
    };
    let save = async |tree: &str, parent: Option<&str>, message: &str, by: &[(&str, OsString)]| {
        let mut save = author.to_vec();
        save.extend(["commit-tree", tree].map(ToOwned::to_owned));
        save.extend(parent.iter().flat_map(|parent| ["-p".to_owned(), (*parent).to_owned()]));
        save.extend(["-F", "-"].map(ToOwned::to_owned));
        let answer = ask_with(folder, &save, message.as_bytes().to_vec(), by, LOCAL).await?;
        if answer.succeeded { Ok(answer.text()) } else { Err(failed(&answer)) }
    };
    let names = [format!("{commit}^^{{tree}}"), format!("{commit}^{{tree}}"), format!("{current}^{{tree}}")];
    let trees = git(folder, &[&["rev-parse".to_owned()][..], &names].concat(), LOCAL).await?.text();
    let [before, after, now] = trees.lines().collect::<Vec<_>>()[..] else {
        return Err(Error::conflict("git_failed", "Git didn't find the files of a commit."));
    };
    // Git 2.38 can't be told where two sides began, so these three commits say it. Nothing leads to them later.
    let start = save(before, None, "", &[]).await?;
    let (ours, theirs) = (save(now, Some(&start), "", &[]).await?, save(after, Some(&start), "", &[]).await?);
    let tree = match combined_files(folder, &ours, &theirs).await? {
        Ok(tree) => tree,
        Err(paths) => return Ok(Err(paths)),
    };
    if tree == now && before != after {
        return Ok(Ok(current.to_owned()));
    }
    let by =
        [("GIT_AUTHOR_NAME", name), ("GIT_AUTHOR_EMAIL", email), ("GIT_AUTHOR_DATE", &format!("@{date}"))];
    let by = by.map(|(variable, value)| (variable, OsString::from(value)));
    Ok(Ok(save(&tree, Some(current), message, &by).await?))
}

async fn note_rewritten(workspace: &Workspace, old: &str, new: &str) -> Result<()> {
    let mut all = Vec::new();
    if let Some(before) = rewritten(workspace).await?
        && is_within(&workspace.folder, &before.new, old).await?
    {
        all = before.old;
    }
    all.insert(0, old.to_owned());
    all.truncate(MOST_REWRITES);
    save_rewritten(workspace, Rewritten { old: all, new: new.to_owned() }).await
}

/// Refuses if that would change a file that isn't committed.
async fn go_to(folder: &Path, old: &str, new: &str, is_own_work: bool) -> Result<()> {
    if commit(folder, "HEAD").await?.as_deref() != Some(old) {
        let text = "There was a new commit at the same moment. Try again.";
        return Err(Error::conflict("line_moved", text));
    }
    let variables: &[_] = if is_own_work { &[(IN_LOG.0, IN_LOG.1.into())] } else { &[] };
    let go = ["reset", "--quiet", "--keep", new];
    let answer = ask_with(folder, &go, Vec::new(), variables, COPY_FILES).await?;
    if answer.succeeded {
        return Ok(());
    }
    Err(Error::conflict("update_failed", format!("Git could not update the files. {}", answer.problem)))
}
