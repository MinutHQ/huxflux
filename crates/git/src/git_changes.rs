use std::{collections::BTreeMap, path::Path};

use huxflux_kernel::Result;
use huxflux_vcs::{Change, ChangeKind, Lines, count_lines, is_within};
use tokio::fs;

use crate::git_command::{IGNORE_NESTED, LOCAL, git};

/// More than this could exceed the longest command line allowed.
const MOST_PATHS: usize = 500;
const LARGEST_TO_COUNT: u64 = 1024 * 1024;

pub(crate) async fn changes(folder: &Path, base: &str, paths: Option<&[String]>) -> Result<Vec<Change>> {
    if paths.is_some_and(<[String]>::is_empty) {
        return Ok(Vec::new());
    }
    let few = paths.filter(|paths| paths.len() <= MOST_PATHS).unwrap_or_default();
    let few = few.iter().map(String::as_str);

    let mut tracked = vec!["diff", "--raw", "--numstat", "-z", "--no-abbrev", "--find-renames"];
    tracked.extend([
        "--no-ext-diff",
        "--no-textconv",
        "--no-color",
        "--no-relative",
        IGNORE_NESTED,
        base,
        "--",
    ]);
    tracked.extend(few.clone());
    let mut untracked = vec!["ls-files", "--others", "--exclude-standard", "-z", "--"];
    untracked.extend(few.clone());
    let mut conflicts = vec!["ls-files", "--unmerged", "-z", "--"];
    conflicts.extend(few);
    let (tracked, untracked, conflicts) = tokio::try_join!(
        git(folder, &tracked, LOCAL),
        git(folder, &untracked, LOCAL),
        git(folder, &conflicts, LOCAL),
    )?;

    let mut found = parse_diff(&String::from_utf8_lossy(&tracked.output));
    for path in String::from_utf8_lossy(&untracked.output).split_terminator('\0') {
        // A repository inside this one is listed as a folder.
        let path = path.trim_end_matches('/');
        let added = lines_in(&folder.join(path)).await.map(|added| Lines { added, removed: 0 });
        let change = match found.remove(path) {
            // No longer tracked, but the file is still there.
            Some(_) => Change { path: path.into(), kind: ChangeKind::Edited, lines: None },
            None => Change { path: path.into(), kind: ChangeKind::Added, lines: added },
        };
        found.insert(path.into(), change);
    }
    // The diff shows these as ordinary edits.
    for entry in String::from_utf8_lossy(&conflicts.output).split_terminator('\0') {
        let path = entry.split_once('\t').map_or(entry, |(_, path)| path);
        let change = Change { path: path.into(), kind: ChangeKind::Conflicted, lines: None };
        found.entry(path.into()).or_insert(change).kind = ChangeKind::Conflicted;
    }
    let wanted = |change: &Change| paths.is_none_or(|paths| is_within(&change.path, paths));
    Ok(found.into_values().filter(wanted).collect())
}

/// Reads the output of `git diff --raw --numstat -z`: all kinds first, then all line counts.
fn parse_diff(output: &str) -> BTreeMap<String, Change> {
    let mut changes = BTreeMap::<String, Change>::new();
    let mut parts = output.split_terminator('\0');
    while let Some(part) = parts.next() {
        if let Some(details) = part.strip_prefix(':') {
            let status = details.rsplit(' ').next().unwrap_or_default();
            let Some(mut path) = parts.next() else { break };
            let kind = match status.chars().next() {
                Some('A') => ChangeKind::Added,
                Some('D') => ChangeKind::Deleted,
                Some('R') => {
                    let from = path.to_owned();
                    path = parts.next().unwrap_or(path);
                    ChangeKind::Renamed { from }
                }
                _ => ChangeKind::Edited,
            };
            changes.insert(path.into(), Change { path: path.into(), kind, lines: None });
            continue;
        }
        let mut columns = part.splitn(3, '\t');
        let (added, removed, path) = (columns.next(), columns.next(), columns.next());
        let path = match path {
            Some("") => {
                parts.next();
                parts.next()
            }
            other => other,
        };
        let number = |text: Option<&str>| text.and_then(|text| text.parse().ok());
        if let (Some(added), Some(removed), Some(change)) =
            (number(added), number(removed), path.and_then(|path| changes.get_mut(path)))
        {
            change.lines = Some(Lines { added, removed });
        }
    }
    changes
}

/// `None` if it can't be counted, for example because the agent removed it a moment ago.
async fn lines_in(file: &Path) -> Option<u64> {
    let details = fs::symlink_metadata(file).await.ok()?;
    if !details.is_file() || details.len() > LARGEST_TO_COUNT {
        return None;
    }
    count_lines(&fs::read(file).await.ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_and_counts_are_matched_by_path() {
        let output = ":100644 100644 a b M\0:odd\0:100644 100644 a b R090\0old\0new\0\
                      :100644 100644 a b M\0image\0\
                      1\t2\t:odd\x003\t0\t\0old\0new\0-\t-\timage\0";
        let changes: Vec<_> = parse_diff(output).into_values().collect();
        let change = |path: &str, kind, lines: Option<(u64, u64)>| {
            let lines = lines.map(|(added, removed)| Lines { added, removed });
            Change { path: path.into(), kind, lines }
        };
        assert_eq!(
            changes,
            [
                change(":odd", ChangeKind::Edited, Some((1, 2))),
                change("image", ChangeKind::Edited, None),
                change("new", ChangeKind::Renamed { from: "old".into() }, Some((3, 0))),
            ]
        );
    }
}
