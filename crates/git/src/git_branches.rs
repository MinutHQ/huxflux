//! The branches where work can start.

use std::{
    collections::{BTreeMap, btree_map::Entry},
    path::Path,
    time::Duration,
};

use huxflux_kernel::Result;
use huxflux_vcs::RepositoryLine;

use crate::{
    git_command::{LOCAL, ask, git},
    git_starts::main_branch,
    git_system::unreachable,
};

/// Somebody waits for the list.
const LISTING: Duration = Duration::from_secs(25);

/// Names mean the same here as where a workspace starts.
pub(crate) async fn branches(repository: &Path) -> Result<Vec<RepositoryLine>> {
    let (main, remotes) = (main_branch(repository).await?, git(repository, &["remote"], LOCAL).await?.text());
    let format = "--format=%(refname)%00%(committerdate:unix)%00%(symref)";
    let arguments = ["for-each-ref", format, "refs/remotes", "refs/heads"];
    let text = git(repository, &arguments, LOCAL).await?.text();
    let mut found: BTreeMap<String, RepositoryLine> = BTreeMap::new();
    for line in text.lines() {
        let mut parts = line.split('\0');
        let (Some(reference), Some(seconds), Some("")) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        let Some((name, only_here)) = name_of(reference, &remotes) else { continue };
        let changed_at_ms = seconds.parse::<i64>().ok().map(|seconds| seconds * 1000);
        match found.entry(name.clone()) {
            Entry::Vacant(free) => {
                free.insert(RepositoryLine { is_main: name == main, name, only_here, changed_at_ms });
            }
            Entry::Occupied(mut known) => {
                let known = known.get_mut();
                known.only_here &= only_here;
                known.changed_at_ms = known.changed_at_ms.max(changed_at_ms);
            }
        }
    }
    Ok(found.into_values().collect())
}

/// With whether only this computer has it.
fn name_of(reference: &str, remotes: &str) -> Option<(String, bool)> {
    if let Some(name) = reference.strip_prefix("refs/heads/") {
        return Some((name.to_owned(), true));
    }
    let name = reference.strip_prefix("refs/remotes/")?;
    let of_origin = name.strip_prefix("origin/").filter(|_| remotes.lines().any(|remote| remote == "origin"));
    Some((of_origin.unwrap_or(name).to_owned(), false))
}

/// Without a copy. `anywhere` only has to exist.
pub(crate) async fn branches_at(url: &str, anywhere: &Path) -> Result<Vec<RepositoryLine>> {
    let arguments = ["ls-remote", "--quiet", "--symref", "--", url, "HEAD", "refs/heads/*"];
    let answer = ask(anywhere, &arguments, LISTING).await?;
    if !answer.succeeded {
        return Err(unreachable(&answer.problem));
    }
    Ok(listed(&answer.text()))
}

fn listed(text: &str) -> Vec<RepositoryLine> {
    let parts = || text.lines().filter_map(|line| line.split_once('\t'));
    let main =
        parts().find_map(|(what, name)| what.strip_prefix("ref: refs/heads/").filter(|_| name == "HEAD"));
    let names = parts().filter_map(|(_, name)| name.strip_prefix("refs/heads/"));
    let line = |name: &str| RepositoryLine {
        name: name.into(),
        is_main: main == Some(name),
        only_here: false,
        changed_at_ms: None,
    };
    names.map(line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_those_that_work_can_start_from() {
        let named = |reference| name_of(reference, "origin\nupstream");
        assert_eq!(named("refs/heads/a/b"), Some(("a/b".into(), true)));
        assert_eq!(named("refs/remotes/origin/a/b"), Some(("a/b".into(), false)));
        assert_eq!(named("refs/remotes/upstream/main"), Some(("upstream/main".into(), false)));
        assert_eq!(named("refs/tags/v1"), None);
    }

    #[test]
    fn the_main_one_is_known_without_a_copy() {
        let text = "ref: refs/heads/main\tHEAD\n1a\tHEAD\n1a\trefs/heads/main\n2b\trefs/heads/fix/a";
        let found: Vec<_> = listed(text).into_iter().map(|line| (line.name, line.is_main)).collect();
        assert_eq!(found, [("main".to_owned(), true), ("fix/a".to_owned(), false)]);
        assert_eq!(listed(""), []);
    }
}
