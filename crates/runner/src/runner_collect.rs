//! Copies what an agent wants to show to the hub. The runner may read more than the agent, and a checked path can be
//! swapped. So each folder is opened from the one above and no link is followed.

use std::{
    collections::HashSet,
    fs::File,
    path::{Component, Path, PathBuf},
};

use futures_util::{StreamExt, TryStreamExt, stream};
use huxflux_kernel::{Error, Result};
use huxflux_protocol::{CollectFiles, CollectedFile, CollectedFiles};
use tokio::task::spawn_blocking;

use crate::{
    runner_commands::Setup,
    runner_files::{FileServer, server},
};

const AT_ONCE: usize = 8;
const DEEPEST: usize = 40;
/// Names that are looked at, also those that don't count.
const MOST_NAMES: usize = 20_000;

pub(crate) async fn collect(setup: &Setup, top: PathBuf, wanted: CollectFiles) -> Result<CollectedFiles> {
    let server = server(setup)?;
    let from = top.clone();
    let paths = spawn_blocking(move || list(&from, &wanted)).await??;
    let copies = paths.into_iter().map(|path| copy(server, &top, path));
    Ok(CollectedFiles { files: stream::iter(copies).buffered(AT_ONCE).try_collect().await? })
}

async fn copy(server: &FileServer, top: &Path, path: String) -> Result<CollectedFile> {
    let (from, name) = (top.to_owned(), path.clone());
    let opened = spawn_blocking(move || match open(&from, &name)? {
        Opened::File(file) => Ok(file),
        Opened::Folder(_) => Err(missing(&name)),
        Opened::Linked => Err(linked(&name)),
        Opened::Changing => Err(changing(&name)),
    });
    let (hash, _) = server.upload(&mut opened.await??.into()).await?;
    Ok(CollectedFile { path, hash })
}

/// Files with their paths in the workspace, each once.
fn list(top: &Path, wanted: &CollectFiles) -> Result<Vec<String>> {
    let mut found = Found { wanted, paths: Vec::new(), known: HashSet::new(), bytes: 0, names: 0 };
    for path in &wanted.paths {
        let path = in_workspace(top, path)?;
        visible(&path, &wanted.hidden)?;
        match open(top, &path)? {
            Opened::File(file) => found.add(path, &file)?,
            Opened::Folder(folder) => found.look(&folder, &path, 0)?,
            Opened::Linked => return Err(linked(&path)),
            Opened::Changing => return Err(changing(&path)),
        }
    }
    if found.paths.is_empty() {
        return Err(Error::not_found("file_missing", "There are no files to publish."));
    }
    Ok(found.paths)
}

struct Found<'a> {
    wanted: &'a CollectFiles,
    paths: Vec<String>,
    known: HashSet<String>,
    bytes: u64,
    names: usize,
}

impl Found<'_> {
    fn add(&mut self, path: String, file: &File) -> Result<()> {
        if !self.known.insert(path.clone()) {
            return Ok(());
        }
        self.bytes = self.bytes.saturating_add(file.metadata()?.len());
        self.paths.push(path);
        let CollectFiles { max_files, max_bytes, .. } = self.wanted;
        if self.paths.len() > *max_files {
            let text = format!("These are more than {max_files} files. Name only what is needed.");
            return Err(Error::invalid("too_large", text));
        }
        if self.bytes > *max_bytes {
            let text = format!("These files have more than {} MB together.", max_bytes >> 20);
            return Err(Error::invalid("too_large", text));
        }
        Ok(())
    }

    /// Leaves out links and everything hidden, such as the data of version control.
    fn look(&mut self, folder: &Folder, path: &str, depth: usize) -> Result<()> {
        let mut names = folder.names(MOST_NAMES.saturating_sub(self.names))?;
        self.names += names.len();
        if self.names >= MOST_NAMES || depth > DEEPEST {
            let text = "This folder has too much in it. Name only what is needed.";
            return Err(Error::invalid("too_large", text));
        }
        names.sort_unstable();
        for name in names.into_iter().filter(|name| !name.starts_with('.')) {
            let path = if path.is_empty() { name.clone() } else { format!("{path}/{name}") };
            match folder.open(&name) {
                Ok(Opened::File(file)) => self.add(path, &file)?,
                Ok(Opened::Folder(folder)) => self.look(&folder, &path, depth + 1)?,
                Ok(Opened::Linked) => return Err(linked(&path)),
                Ok(Opened::Changing) => return Err(changing(&path)),
                Err(_) => {}
            }
        }
        Ok(())
    }
}

/// Agents also use whole paths.
fn in_workspace(top: &Path, path: &str) -> Result<String> {
    let outside = || {
        let text = format!("{path:?} isn't in your workspace. Copy it there first.");
        Error::denied("outside_workspace", text)
    };
    let real = std::fs::canonicalize(top).unwrap_or_else(|_| top.to_owned());
    let path = Path::new(path);
    let path = path.strip_prefix(top).or_else(|_| path.strip_prefix(&real)).unwrap_or(path);
    let mut parts = Vec::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::Normal(name) => parts.push(name.to_str().ok_or_else(outside)?),
            _ => return Err(outside()),
        }
    }
    Ok(parts.join("/"))
}

/// Agents name such files by mistake, and what is in them can't be taken back once it was shown.
fn visible(path: &str, allowed: &[String]) -> Result<()> {
    let is_closed = |name: &&str| name.starts_with('.') && !allowed.iter().any(|allowed| allowed == name);
    let Some(name) = path.split('/').find(is_closed) else { return Ok(()) };
    let text = format!(
        "{path} was not published, because {name} is hidden. Such files often have passwords in them. Leave it \
         out. If it has to be shown, ask the user to allow {name} in the settings for artifacts."
    );
    Err(Error::denied("hidden_file", text))
}

fn linked(path: &str) -> Error {
    let text = format!(
        "{path} was not published, because it is a hard link: the same file has another name somewhere else. \
         Publish a copy of it."
    );
    Error::denied("linked_file", text)
}

fn changing(path: &str) -> Error {
    let text = format!("{path} keeps changing. Publish it when it is done, or publish a copy of it.");
    Error::conflict("file_changed", text)
}

fn missing(path: &str) -> Error {
    let text = format!("There is no file {path}. Links and hidden places aren't followed.");
    Error::not_found("file_missing", text)
}

fn open(top: &Path, path: &str) -> Result<Opened> {
    let gone = |_| Error::not_found("workspace_missing", "The workspace's folder is gone.");
    let mut place = Opened::Folder(Folder::top(top).map_err(gone)?);
    for name in path.split('/').filter(|name| !name.is_empty()) {
        let Opened::Folder(folder) = place else { return Err(missing(path)) };
        place = folder.open(name).map_err(|_| missing(path))?;
    }
    Ok(place)
}

enum Opened {
    File(File),
    Folder(Folder),
    /// It has another name, maybe in a place that its agent can't read.
    Linked,
    /// Nobody can say what it is while it changes all the time.
    Changing,
}

#[cfg(unix)]
use unix::Folder;

#[cfg(unix)]
mod unix {
    use std::{
        fs::File,
        io,
        os::{fd::OwnedFd, unix::fs::MetadataExt},
        path::Path,
        time::{Duration, SystemTime, UNIX_EPOCH},
    };

    use rustix::fs::{Dir, Mode, OFlags, open, openat};

    use super::Opened;

    pub(super) struct Folder(OwnedFd);

    /// A pipe would otherwise wait for someone to write.
    const HOW: OFlags = OFlags::RDONLY.union(OFlags::CLOEXEC).union(OFlags::NONBLOCK);

    /// The time of a change can be this much too early, because the system reads its clock only now and then.
    const INEXACT: Duration = Duration::from_millis(20);
    const TRIES: u32 = 50;

    impl Folder {
        pub(super) fn top(path: &Path) -> io::Result<Self> {
            Ok(Self(open(path, HOW | OFlags::DIRECTORY, Mode::empty())?))
        }

        /// Every new or removed name renews the time of a change. If that is older than the moment before the file
        /// was opened, it had the same number of names then.
        #[expect(clippy::disallowed_methods, reason = "this always runs on a thread that may wait")]
        pub(super) fn open(&self, name: &str) -> io::Result<Opened> {
            for _ in 0..TRIES {
                let before = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
                let file = File::from(openat(&self.0, name, HOW | OFlags::NOFOLLOW, Mode::empty())?);
                let about = file.metadata()?;
                if about.is_dir() {
                    return Ok(Opened::Folder(Self(file.into())));
                } else if !about.is_file() {
                    return Err(io::ErrorKind::InvalidInput.into());
                } else if about.nlink() > 1 {
                    return Ok(Opened::Linked);
                }
                let seconds = u64::try_from(about.ctime()).unwrap_or(u64::MAX);
                let nanos = u32::try_from(about.ctime_nsec()).unwrap_or_default();
                if Duration::new(seconds, nanos).saturating_add(INEXACT) < before {
                    return Ok(Opened::File(file));
                }
                std::thread::sleep(INEXACT);
            }
            Ok(Opened::Changing)
        }

        /// Those that aren't text are left out.
        pub(super) fn names(&self, most: usize) -> io::Result<Vec<String>> {
            let mut names = Vec::new();
            for entry in Dir::read_from(&self.0)?.take(most) {
                names.extend(entry?.file_name().to_str().ok().map(Into::into));
            }
            Ok(names)
        }
    }
}

/// Here, a folder can still be swapped for a link between the two steps of `open`.
#[cfg(not(unix))]
struct Folder(PathBuf);

#[cfg(not(unix))]
impl Folder {
    fn top(path: &Path) -> std::io::Result<Self> {
        Ok(Self(std::fs::canonicalize(path)?))
    }

    fn open(&self, name: &str) -> std::io::Result<Opened> {
        let path = self.0.join(name);
        let kind = std::fs::symlink_metadata(&path)?.file_type();
        if kind.is_dir() {
            Ok(Opened::Folder(Self(path)))
        } else if kind.is_file() {
            Ok(Opened::File(File::open(path)?))
        } else {
            Err(std::io::ErrorKind::InvalidInput.into())
        }
    }

    fn names(&self, most: usize) -> std::io::Result<Vec<String>> {
        let mut names = Vec::new();
        for entry in std::fs::read_dir(&self.0)?.take(most) {
            names.extend(entry?.file_name().into_string().ok());
        }
        Ok(names)
    }
}
