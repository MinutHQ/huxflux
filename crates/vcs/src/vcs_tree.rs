//! Reading and copying whole folders. Blocks, so call it through `spawn_blocking`.
#![expect(clippy::disallowed_methods, reason = "runs on a thread for blocking work")]

use std::{
    collections::{BTreeMap, VecDeque},
    fs,
    io::{self, Read},
    path::{Path, PathBuf},
    time::Duration,
};

use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use huxflux_kernel::{FileHash, FileHasher};

use crate::{Change, ChangeKind, Lines, count_lines, is_within};

const LARGEST_TO_COUNT: u64 = 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Item {
    File { size: u64 },
    Link { target: PathBuf },
}

/// Every file and link, by its path from the top. Links are not followed.
fn items(top: &Path) -> io::Result<BTreeMap<String, Item>> {
    let mut found = BTreeMap::new();
    let mut folders = vec![(top.to_owned(), String::new())];
    while let Some((folder, prefix)) = folders.pop() {
        for entry in fs::read_dir(&folder)? {
            let entry = entry?;
            let path = format!("{prefix}{}", entry.file_name().to_string_lossy());
            let kind = entry.file_type()?;
            if kind.is_dir() {
                folders.push((entry.path(), format!("{path}/")));
            } else if kind.is_symlink() {
                found.insert(path, Item::Link { target: fs::read_link(entry.path())? });
            } else if kind.is_file() {
                found.insert(path, Item::File { size: entry.metadata()?.len() });
            }
        }
    }
    Ok(found)
}

/// Folder by folder from the top, so that the first ones are not the deepest.
pub(crate) fn files(top: &Path, most: usize) -> Vec<String> {
    let mut found = Vec::new();
    let mut folders = VecDeque::from([(top.to_owned(), String::new())]);
    while let Some((folder, prefix)) = folders.pop_front() {
        // One that can't be opened, or was deleted a moment ago, hides only itself.
        let Ok(entries) = fs::read_dir(&folder) else { continue };
        for entry in entries.flatten() {
            let path = format!("{prefix}{}", entry.file_name().to_string_lossy());
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                folders.push_back((entry.path(), format!("{path}/")));
            } else if found.len() == most {
                return found;
            } else {
                found.push(path);
            }
        }
    }
    found
}

/// The same for the same files.
pub(crate) fn fingerprint(top: &Path) -> io::Result<String> {
    let mut hasher = FileHasher::default();
    for (path, item) in items(top)? {
        let content = match item {
            Item::File { .. } => hash(&top.join(&path))?.to_string(),
            Item::Link { target } => target.to_string_lossy().into_owned(),
        };
        hasher.update(format!("{path}\0{content}\0").as_bytes());
    }
    Ok(hasher.finish().to_string())
}

fn hash(path: &Path) -> io::Result<FileHash> {
    let (mut file, mut hasher, mut buffer) =
        (fs::File::open(path)?, FileHasher::default(), vec![0; 256 * 1024]);
    loop {
        match file.read(&mut buffer)? {
            0 => return Ok(hasher.finish()),
            count => hasher.update(buffer.get(..count).unwrap_or_default()),
        }
    }
}

/// Leaves out what is neither a file nor a link, such as a socket.
pub(crate) fn pack(top: &Path, file: &Path) -> io::Result<()> {
    let output = GzEncoder::new(fs::File::create(file)?, Compression::default());
    let mut archive = tar::Builder::new(output);
    archive.follow_symlinks(false);
    for path in items(top)?.keys() {
        archive.append_path_with_name(top.join(path), path)?;
    }
    archive.into_inner()?.finish()?;
    Ok(())
}

/// Nothing in it can reach outside of `top`.
pub(crate) fn unpack(file: &Path, top: &Path) -> io::Result<()> {
    fs::create_dir_all(top)?;
    tar::Archive::new(GzDecoder::new(fs::File::open(file)?)).unpack(top)
}

pub(crate) fn copy(from: &Path, to: &Path) -> io::Result<()> {
    let mut folders = vec![(from.to_owned(), to.to_owned())];
    while let Some((from, to)) = folders.pop() {
        fs::create_dir_all(&to)?;
        for entry in fs::read_dir(&from)? {
            let entry = entry?;
            let (kind, target) = (entry.file_type()?, to.join(entry.file_name()));
            if kind.is_dir() {
                folders.push((entry.path(), target));
            } else if kind.is_symlink() {
                link(&fs::read_link(entry.path())?, &target)?;
            } else if kind.is_file() {
                fs::copy(entry.path(), target)?;
            }
        }
    }
    Ok(())
}

#[cfg(unix)]
fn link(target: &Path, at: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(target, at)
}

#[cfg(windows)]
fn link(target: &Path, at: &Path) -> io::Result<()> {
    std::os::windows::fs::symlink_file(target, at)
}

pub(crate) fn compare(before: &Path, after: &Path, only: Option<&[String]>) -> io::Result<Vec<Change>> {
    let (old, new) = (items(before)?, items(after)?);
    let mut paths: Vec<&String> = old.keys().chain(new.keys()).collect();
    paths.sort_unstable();
    paths.dedup();
    let mut changes = Vec::new();
    for path in paths {
        if only.is_some_and(|only| !is_within(path, only)) {
            continue;
        }
        let (old_file, new_file) = (before.join(path), after.join(path));
        let (kind, lines) = match (old.get(path), new.get(path)) {
            (None, Some(item)) => (ChangeKind::Added, count(&new_file, item, |added| (added, 0))?),
            (Some(item), None) => (ChangeKind::Deleted, count(&old_file, item, |removed| (0, removed))?),
            (Some(old), Some(new)) if differs(&old_file, old, &new_file, new)? => {
                (ChangeKind::Edited, compare_lines(&old_file, old, &new_file, new)?)
            }
            _ => continue,
        };
        changes.push(Change { path: path.clone(), kind, lines });
    }
    Ok(changes)
}

fn differs(old_file: &Path, old: &Item, new_file: &Path, new: &Item) -> io::Result<bool> {
    if old != new {
        return Ok(true);
    }
    Ok(matches!(old, Item::File { .. }) && fs::read(old_file)? != fs::read(new_file)?)
}

fn can_count(item: &Item) -> bool {
    matches!(item, Item::File { size } if *size <= LARGEST_TO_COUNT)
}

fn count(file: &Path, item: &Item, lines: impl Fn(u64) -> (u64, u64)) -> io::Result<Option<Lines>> {
    if !can_count(item) {
        return Ok(None);
    }
    Ok(count_lines(&fs::read(file)?).map(lines).map(|(added, removed)| Lines { added, removed }))
}

fn compare_lines(old_file: &Path, old: &Item, new_file: &Path, new: &Item) -> io::Result<Option<Lines>> {
    if !can_count(old) || !can_count(new) {
        return Ok(None);
    }
    let (old, new) = (fs::read(old_file)?, fs::read(new_file)?);
    if count_lines(&old).is_none() || count_lines(&new).is_none() {
        return Ok(None);
    }
    let (old, new) = (String::from_utf8_lossy(&old), String::from_utf8_lossy(&new));
    let diff = similar::TextDiff::configure().timeout(Duration::from_millis(200)).diff_lines(&*old, &*new);
    let mut lines = Lines { added: 0, removed: 0 };
    for change in diff.iter_all_changes() {
        match change.tag() {
            similar::ChangeTag::Insert => lines.added += 1,
            similar::ChangeTag::Delete => lines.removed += 1,
            similar::ChangeTag::Equal => {}
        }
    }
    Ok(Some(lines))
}
