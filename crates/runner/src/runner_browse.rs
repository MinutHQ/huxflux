//! Shows the user what is in a workspace. An agent can put anything there, also links to other places.

#![expect(clippy::disallowed_methods, reason = "runs on a thread for blocking work")]

use std::{
    collections::HashSet,
    fs::{self, DirEntry, File},
    io::{self, Read},
    path::{Component, Path, PathBuf},
};

use base64::{Engine, engine::general_purpose::STANDARD};
use huxflux_kernel::{Error, Result};
use huxflux_protocol::{EntryKind, FileContent, FolderEntry, FolderList, FoundFiles, Search, Shown};
use huxflux_vcs::{VersionControl, Workspace};
use tokio::task::spawn_blocking;

use crate::runner_listings::Listings;

const MOST_ENTRIES: usize = 2000;
const LONGEST_TEXT: u64 = 1024 * 1024;
/// It travels in one message, which other messages of this machine wait for.
const LARGEST_IMAGE: u64 = 4 * 1024 * 1024;
/// Files that are looked at in a search.
const MOST_FILES: usize = 300_000;
const MOST_FOUND: usize = 200;

pub(crate) async fn list(top: &Path, path: &str) -> Result<FolderList> {
    let (top, path) = (top.to_owned(), path.to_owned());
    spawn_blocking(move || {
        let (top, folder) = inside(&top, &path)?;
        list_now(&top, &folder)
    })
    .await?
}

pub(crate) async fn read(top: &Path, path: &str) -> Result<FileContent> {
    let (top, path) = (top.to_owned(), path.to_owned());
    spawn_blocking(move || read_now(&inside(&top, &path)?.1)).await?
}

pub(crate) async fn find(
    listings: &Listings,
    system: &dyn VersionControl,
    workspace: &Workspace,
    search: Search,
) -> Result<FoundFiles> {
    let top = workspace.folder.clone();
    let files = listings.get((top.clone(), None), system.files(workspace, MOST_FILES)).await?;
    // Version control also knows files that are gone, and links that lead elsewhere.
    let can_open = move |path: &str| {
        inside(&top, path)
            .is_ok_and(|(_, real)| if path.ends_with('/') { real.is_dir() } else { real.is_file() })
    };
    Ok(spawn_blocking(move || chosen(&files, &search, can_open)).await?)
}

/// For a repository without a workspace. Its files may not be on the disk one by one, so nothing is opened.
pub(crate) async fn find_before(
    listings: &Listings,
    system: &dyn VersionControl,
    repository: &Path,
    base: Option<&str>,
    search: Search,
) -> Result<FoundFiles> {
    // Never the same as a workspace, which can be this very folder.
    let what = (repository.to_owned(), Some(base.unwrap_or_default().to_owned()));
    let files = listings.get(what, system.repository_files(repository, base, MOST_FILES)).await?;
    Ok(spawn_blocking(move || chosen(&files, &search, |_| true)).await?)
}

fn chosen(files: &[String], search: &Search, can_open: impl Fn(&str) -> bool) -> FoundFiles {
    let is_everything = files.len() < MOST_FILES;
    let mut paths: Vec<_> = files.iter().map(String::as_str).collect();
    if search.folders {
        paths.extend(folders_of(files));
    }
    let limit = search.limit.min(MOST_FOUND);
    let fitting = best(paths, &search.text).into_iter().filter(|path| can_open(path));
    let mut paths: Vec<_> = fitting.take(limit + 1).map(String::from).collect();
    let complete = is_everything && paths.len() <= limit;
    paths.truncate(limit);
    FoundFiles { paths, complete }
}

/// Each with a slash at its end.
fn folders_of(files: &[String]) -> HashSet<&str> {
    let (mut found, mut last) = (HashSet::new(), "");
    for path in files {
        let folder = path.rfind('/').and_then(|end| path.get(..=end)).unwrap_or_default();
        // Neighbours in the list are often in the same one.
        if folder != last {
            found.extend(folder.match_indices('/').filter_map(|(end, _)| folder.get(..=end)));
            last = folder;
        }
    }
    found
}

/// The real place of the workspace, and of a path in it. Fails if a link leads out.
pub(crate) fn inside(top: &Path, path: &str) -> Result<(PathBuf, PathBuf)> {
    let is_plain = Path::new(path).components().all(|part| matches!(part, Component::Normal(_)));
    if !is_plain || path.contains('\0') {
        return Err(Error::invalid(
            "invalid_path",
            "Use a path from the top of the workspace, without \"..\".",
        ));
    }
    let top = fs::canonicalize(top)
        .map_err(|_| Error::not_found("workspace_missing", "The workspace's folder is gone."))?;
    let real = fs::canonicalize(top.join(path))
        .map_err(|_| Error::not_found("file_missing", format!("Nothing at {path} can be opened.")))?;
    if !real.starts_with(&top) {
        let text = "This link leads out of the workspace, so it isn't opened here.";
        return Err(Error::denied("outside_workspace", text));
    }
    Ok((top, real))
}

fn list_now(top: &Path, folder: &Path) -> Result<FolderList> {
    if !folder.is_dir() {
        return Err(Error::invalid("not_a_folder", "This is a file, not a folder."));
    }
    let mut entries = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        // Gone if it was deleted a moment ago.
        if let Ok((kind, link)) = kind_of(top, &entry) {
            entries.push((kind, entry.file_name().to_string_lossy().into_owned(), link, entry.path()));
        }
    }
    entries.sort_by_cached_key(|(kind, name, ..)| (*kind, name.to_lowercase(), name.clone()));
    let left_out = entries.len().saturating_sub(MOST_ENTRIES) as u64;
    entries.truncate(MOST_ENTRIES);
    let entries = entries.into_iter().map(|(kind, name, link, path)| {
        let size = (kind == EntryKind::File).then(|| fs::metadata(path).ok()).flatten();
        FolderEntry { name, kind, link, size: size.map(|found| found.len()) }
    });
    Ok(FolderList { entries: entries.collect(), left_out })
}

fn kind_of(top: &Path, entry: &DirEntry) -> io::Result<(EntryKind, bool)> {
    let mut kind = entry.file_type()?;
    let link = kind.is_symlink();
    if link {
        match fs::canonicalize(entry.path()) {
            Ok(real) if real.starts_with(top) => kind = fs::metadata(real)?.file_type(),
            _ => return Ok((EntryKind::Closed, true)),
        }
    }
    // A name that isn't text can't be asked for.
    Ok((
        if entry.file_name().to_str().is_none() {
            EntryKind::Closed
        } else if kind.is_dir() {
            EntryKind::Folder
        } else if kind.is_file() {
            EntryKind::File
        } else {
            EntryKind::Closed
        },
        link,
    ))
}

fn read_now(path: &Path) -> Result<FileContent> {
    let not_a_file = || Error::invalid("not_a_file", "This is not a file that can be shown.");
    // Before opening it, because that alone can do something with a device.
    if !fs::metadata(path)?.is_file() {
        return Err(not_a_file());
    }
    let mut file = open(path)?;
    let found = file.metadata()?;
    if !found.is_file() {
        return Err(not_a_file());
    }
    let size = found.len();
    let mut start = Vec::new();
    Read::by_ref(&mut file).take(LONGEST_TEXT).read_to_end(&mut start)?;
    let shown = if let Some(media_type) = image_type(&start) {
        if size > LARGEST_IMAGE {
            Shown::TooLarge
        } else {
            file.take(LARGEST_IMAGE).read_to_end(&mut start)?;
            Shown::Image { media_type: media_type.into(), base64: STANDARD.encode(start) }
        }
    } else if start.iter().take(8000).any(|byte| *byte == 0) {
        Shown::Binary
    } else {
        let cut = size > start.len() as u64;
        Shown::Text { text: as_text(start, cut), cut }
    };
    Ok(FileContent { size, shown })
}

/// Never waits, not even if an agent has put a pipe in the place of the file a moment ago.
fn open(path: &Path) -> io::Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::custom_flags(
        &mut options,
        rustix::fs::OFlags::NONBLOCK.bits().cast_signed(),
    );
    options.open(path)
}

fn as_text(mut content: Vec<u8>, cut: bool) -> String {
    if cut
        && let Err(error) = std::str::from_utf8(&content)
        && error.error_len().is_none()
    {
        // Half a letter at the end.
        content.truncate(error.valid_up_to());
    }
    String::from_utf8(content).unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned())
}

/// By content, because a wrong type in a browser can be dangerous. Only types that hold no scripts.
fn image_type(start: &[u8]) -> Option<&'static str> {
    let is_webp = start.starts_with(b"RIFF") && start.get(8..12) == Some(b"WEBP");
    match start {
        _ if start.starts_with(b"\x89PNG\r\n\x1a\n") => Some("image/png"),
        _ if start.starts_with(b"\xff\xd8\xff") => Some("image/jpeg"),
        _ if start.starts_with(b"GIF87a") || start.starts_with(b"GIF89a") => Some("image/gif"),
        _ if is_webp => Some("image/webp"),
        _ => None,
    }
}

/// Those with every word. First the ones whose own name fits the last word best, then short ones.
fn best<'a>(files: Vec<&'a str>, text: &str) -> Vec<&'a str> {
    let text = text.to_lowercase();
    let words: Vec<&str> = text.split_whitespace().collect();
    let last = words.last().copied().unwrap_or_default();
    let mut found: Vec<(u8, usize, &str)> = files
        .into_iter()
        .filter_map(|path| {
            let lower = path.to_lowercase();
            if !words.iter().all(|word| lower.contains(word)) {
                return None;
            }
            let name = lower.trim_end_matches('/').rsplit('/').next().unwrap_or(&lower);
            let rank = match name.find(last) {
                Some(0) if name.len() == last.len() => 0,
                Some(0) => 1,
                Some(_) => 2,
                None => 3,
            };
            Some((rank, path.len(), path))
        })
        .collect();
    found.sort_unstable();
    found.into_iter().map(|(.., path)| path).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_that_was_meant_comes_first() {
        let files = ["src/app/main.rs", "main.rs.bak/x", "src/domain.rs", "docs/Main.rs", "a/main.rsx"];
        let found = |text| best(files.into(), text);
        let expected = ["docs/Main.rs", "src/app/main.rs", "a/main.rsx", "src/domain.rs", "main.rs.bak/x"];
        assert_eq!(found("main.rs"), expected);
        assert_eq!(found("src MAIN"), ["src/app/main.rs", "src/domain.rs"]);
        assert_eq!(found("nothing"), [""; 0]);
        assert_eq!(found("").len(), files.len());
    }

    #[test]
    fn folders_are_found_too_if_wanted() {
        let files = ["src/app/main.rs", "src/app.rs", "app"].map(String::from);
        let find = |text: &str, folders| {
            let search = Search { text: text.into(), limit: 10, folders };
            chosen(&files, &search, |_| true).paths
        };
        assert_eq!(find("app", true), ["app", "src/app/", "src/app.rs", "src/app/main.rs"]);
        assert_eq!(find("app/", true), ["src/app/", "src/app/main.rs"]);
        assert_eq!(find("app", false), ["app", "src/app.rs", "src/app/main.rs"]);
        assert_eq!(find("", true), ["app", "src/", "src/app/", "src/app.rs", "src/app/main.rs"]);
    }

    #[test]
    fn text_is_never_cut_inside_a_letter() {
        assert_eq!(as_text(b"a\xc3".into(), true), "a");
        assert_eq!(as_text("aå".into(), true), "aå");
        assert_eq!(as_text(b"\xe5 b".into(), true), "\u{fffd} b", "not UTF-8 at all");
    }
}
