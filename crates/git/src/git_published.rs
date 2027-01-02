//! What was pushed from a worktree. Git notes every push in the log of the branch's copy, whichever program did it.

use std::{
    collections::{BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
};

use huxflux_kernel::Result;
use huxflux_vcs::{Beginning, Published, Revision};

use crate::{
    git_command::{LOCAL, ask, failed, git, worktree},
    git_line::checked_out,
};

const PUSHED: &str = "update by push";
/// Longer logs are cut, because only the newest work can still be about to be reviewed.
const NEWEST: &str = "--max-count=2000";
const MOST_LINES: usize = 20;
const MOST_COMMITS: usize = 50;

/// What this worktree has had checked out.
#[derive(Default)]
struct Own {
    /// Commits that were made here, not only opened.
    made: HashSet<String>,
    /// No other worktree can have this branch checked out, so a push of it is ours too.
    branch: Option<String>,
    /// Commits opened as that branch, and since when.
    opened: HashMap<String, u64>,
    /// Newest first.
    lines: Vec<String>,
}

pub(crate) struct Remote {
    pub(crate) name: String,
    pub(crate) address: String,
}

struct LogEntry {
    commit: String,
    name: String,
    at_s: u64,
    action: String,
}

pub(crate) async fn published(folder: &Path, since_s: u64) -> Result<Vec<Published>> {
    let remotes = remotes(folder).await?;
    if remotes.is_empty() {
        return Ok(Vec::new());
    }
    let own = own(folder, since_s).await?;
    let copies = git(folder, &["for-each-ref", "--format=%(objectname) %(refname)", "refs/remotes"], LOCAL);
    let copies = copies.await?.text();
    let is_own = |(commit, name): &(&str, &str)| {
        let line = place(&remotes, name).map(|(_, line)| line);
        own.made.contains(*commit) || line.is_some_and(|line| own.lines.iter().any(|own| own == line))
    };
    let names: Vec<&str> =
        copies.lines().filter_map(|copy| copy.split_once(' ')).filter(is_own).map(|(_, name)| name).collect();
    let mut all: Vec<Published> = Vec::new();
    for entry in log(folder, &names).await? {
        let Some((remote, line)) = place(&remotes, &entry.name) else { continue };
        let was_open = own.opened.get(&entry.commit).is_some_and(|since_s| entry.at_s >= *since_s);
        let is_ours = own.made.contains(&entry.commit) || (was_open && own.branch.as_deref() == Some(line));
        if entry.action != PUSHED || !is_ours {
            continue;
        }
        let known =
            |known: &&mut Published| known.address == remote.address && known.line.as_deref() == Some(line);
        let revision = Revision(entry.commit);
        match all.iter_mut().find(known) {
            Some(known) if known.revisions.len() >= MOST_COMMITS || known.revisions.contains(&revision) => {}
            Some(known) => known.revisions.push(revision),
            None => all.push(Published {
                address: remote.address.clone(),
                line: Some(line.to_owned()),
                revisions: vec![revision],
            }),
        }
    }
    all.sort_by(|a, b| (&a.address, &a.line).cmp(&(&b.address, &b.line)));
    Ok(all)
}

pub(crate) async fn published_files(folder: &Path, since_s: u64) -> Result<Vec<PathBuf>> {
    let shared = folder.join(git(folder, &["rev-parse", "--git-common-dir"], LOCAL).await?.text());
    let logs = shared.join("logs/refs/remotes");
    // A new address appears as a new folder. The other one replaces these logs in Git's newer storage format.
    let mut files = vec![logs.join("*"), shared.join("reftable/tables.list")];
    let own = own(folder, since_s).await?;
    for remote in remotes(folder).await? {
        files.extend(own.lines.iter().map(|line| logs.join(&remote.name).join(line)));
    }
    Ok(files)
}

pub(crate) async fn other_folders(folder: &Path) -> Result<Vec<PathBuf>> {
    let answer = worktree(folder, &["list", "--porcelain", "-z"]).await?;
    let text = String::from_utf8_lossy(&answer.output).into_owned();
    let folders = text.split('\0').filter_map(|line| line.strip_prefix("worktree ")).map(PathBuf::from);
    let here = folder.canonicalize()?;
    // The first is the repository's own folder.
    Ok(folders.skip(1).filter(|other| *other != here && other != folder).collect())
}

pub(crate) async fn beginning(folder: &Path, since_s: u64, other: &Path) -> Result<Option<Beginning>> {
    let Some(first) = log(other, &["HEAD"]).await?.pop() else { return Ok(None) };
    let is_inside = other.starts_with(folder) || other.starts_with(folder.canonicalize()?);
    let from_here = is_inside || own(folder, since_s).await?.made.contains(&first.commit);
    let at_ms = i64::try_from(first.at_s * 1000).unwrap_or(i64::MAX);
    Ok(Some(Beginning { at_ms, from_here }))
}

async fn own(folder: &Path, since_s: u64) -> Result<Own> {
    let branch = checked_out(folder).await?;
    let mut own = Own { lines: branch.clone().into_iter().collect(), branch, ..Own::default() };
    for LogEntry { commit, at_s, action, .. } in log(folder, &["HEAD"]).await? {
        if at_s < since_s {
            break;
        }
        let mut names = Vec::new();
        if let Some((from, to)) =
            action.strip_prefix("checkout: moving from ").and_then(|move_| move_.split_once(" to "))
        {
            if own.branch.as_deref() == Some(to) {
                own.opened.insert(commit, at_s);
            }
            names.extend([to, from]);
        } else if let Some((from, to)) = action
            .strip_prefix("Branch: renamed refs/heads/")
            .and_then(|renamed| renamed.split_once(" to refs/heads/"))
        {
            names.extend([to, from]);
        } else if action.is_empty() {
            // The folder was made with this. In a copy, it can be work that nobody published yet.
            own.opened.insert(commit, at_s);
        } else if is_work(&action) {
            own.made.insert(commit);
        }
        for name in names {
            if own.lines.len() < MOST_LINES && !own.lines.iter().any(|known| known == name) {
                own.lines.push(name.to_owned());
            }
        }
    }
    Ok(own)
}

/// Everything else opens a commit that was already there.
fn is_work(action: &str) -> bool {
    // What follows can be a commit's own message, which can say anything.
    let (step, result) = action.split_once(": ").unwrap_or((action, ""));
    let opens = ["", "reset", "clone", "Branch"].contains(&step)
        || ["(start)", "(finish)", "(abort)"].iter().any(|part| step.ends_with(part));
    let takes_over = result == "Fast-forward" && (step.starts_with("merge") || step.starts_with("pull"));
    !opens && !takes_over
}

/// Newest first for each name. A name without a log has no entries.
async fn log(folder: &Path, names: &[&str]) -> Result<Vec<LogEntry>> {
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let format = "--format=%H%x00%gD%x00%gs";
    let mut arguments =
        vec!["log", "--walk-reflogs", "--no-show-signature", "--date=unix", NEWEST, "-z", format];
    arguments.extend(names);
    arguments.push("--");
    let answer = ask(folder, &arguments, LOCAL).await?;
    if !answer.succeeded {
        return Err(failed(&answer));
    }
    let text = String::from_utf8_lossy(&answer.output).into_owned();
    let mut parts = text.split('\0');
    let mut entries = Vec::new();
    while let (Some(commit), Some(at), Some(action)) = (parts.next(), parts.next(), parts.next()) {
        let Some((name, time)) = at.rsplit_once("@{") else { continue };
        let at_s = time.trim_end_matches('}').parse().unwrap_or_default();
        entries.push(LogEntry { commit: commit.into(), name: name.into(), at_s, action: action.into() });
    }
    Ok(entries)
}

pub(crate) async fn remotes(folder: &Path) -> Result<Vec<Remote>> {
    let text = git(folder, &["remote", "--verbose"], LOCAL).await?.text();
    let pushes = text.lines().filter_map(|line| line.strip_suffix(" (push)")?.split_once('\t'));
    let names: BTreeSet<&str> = pushes.clone().map(|(name, _)| name).collect();
    // One name can have several addresses. The first is enough, because all get the same work.
    let first = |name: &str| pushes.clone().find(|(other, _)| *other == name).map(|(_, address)| address);
    Ok(names
        .into_iter()
        .filter_map(|name| Some(Remote { name: name.into(), address: without_password(first(name)?) }))
        .collect())
}

/// `refs/remotes/origin/a/b` is the line `a/b` of `origin`. The name of a remote can contain `/` too.
fn place<'a, 'b>(remotes: &'a [Remote], name: &'b str) -> Option<(&'a Remote, &'b str)> {
    let rest = name.strip_prefix("refs/remotes/")?;
    let line = |remote: &Remote| rest.strip_prefix(&remote.name)?.strip_prefix('/');
    let matches = remotes.iter().filter_map(|remote| Some((remote, line(remote)?)));
    matches.max_by_key(|(remote, _)| remote.name.len())
}

/// A user name alone can be a token too. Only SSH needs one.
pub(crate) fn without_password(address: &str) -> String {
    let Some((scheme, rest)) = address.split_once("://") else { return address.to_owned() };
    let (mut host, mut path) = rest.split_once('/').unwrap_or((rest, ""));
    // A password with a `/` ends the host too early, and its start looks like a port.
    let place = host.rsplit('@').next().unwrap_or(host);
    let port = place.split_once(':').filter(|_| !place.starts_with('['));
    if let Some((_, behind)) = rest.rsplit_once('@')
        && port.is_some_and(|(_, port)| !port.chars().all(|c| c.is_ascii_digit()))
    {
        (host, path) = behind.split_once('/').unwrap_or((behind, ""));
    }
    let host = match host.rsplit_once('@') {
        Some((who, host)) if scheme == "ssh" => {
            let who = who.replace("%3A", ":").replace("%3a", ":");
            format!("{}@{host}", who.split(':').next().unwrap_or_default())
        }
        Some((_, host)) => host.to_owned(),
        None => host.to_owned(),
    };
    format!("{scheme}://{host}/{path}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn addresses_never_hold_a_password() {
        for (address, expected) in [
            ("https://me:secret@example.com/a/b.git", "https://example.com/a/b.git"),
            ("https://secret@example.com/a@b", "https://example.com/a@b"),
            ("https://example.com/a/b", "https://example.com/a/b"),
            ("ssh://git:secret@example.com:22/a", "ssh://git@example.com:22/a"),
            ("ssh://git%3Asecret@example.com/a", "ssh://git@example.com/a"),
            ("git@example.com:a/b.git", "git@example.com:a/b.git"),
            ("/home/me/a", "/home/me/a"),
            ("https://me:sec/ret@example.com/a", "https://example.com/a"),
            ("ssh://me:sec/ret@example.com/a", "ssh://example.com/a"),
            ("https://[::1]:80/a@b", "https://[::1]:80/a@b"),
            ("https://example.com:80/a@b", "https://example.com:80/a@b"),
        ] {
            assert_eq!(without_password(address), expected);
        }
    }

    #[test]
    fn only_new_work_counts_as_made_here() {
        for work in [
            "commit: a",
            "commit: Fast-forward",
            "commit (amend): a",
            "commit (initial): a",
            "cherry-pick: a",
            "rebase (pick): a",
            "rebase (continue): a",
            "pull --rebase origin main (pick): a",
            "merge other: Merge made by the 'ort' strategy.",
            "revert: a",
            "am: a",
        ] {
            assert!(is_work(work), "{work}");
        }
        for other in [
            "",
            "reset: moving to HEAD~1",
            "merge origin/main: Fast-forward",
            "clone: from x",
            "rebase (start): checkout origin/main",
            "rebase (finish): returning to refs/heads/a",
        ] {
            assert!(!is_work(other), "{other}");
        }
    }

    #[test]
    fn a_line_belongs_to_the_remote_with_the_longest_name() {
        let remote = |name: &str| Remote { name: name.into(), address: String::new() };
        let remotes = [remote("me"), remote("me/fork")];
        let found = |name| place(&remotes, name).map(|(remote, line)| (remote.name.as_str(), line));
        assert_eq!(found("refs/remotes/me/a/b"), Some(("me", "a/b")));
        assert_eq!(found("refs/remotes/me/fork/a"), Some(("me/fork", "a")));
        assert_eq!(found("refs/remotes/you/a"), None);
    }
}
