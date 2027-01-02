//! Which folders a program sees, and what it may change there.

use std::{
    collections::BTreeMap,
    io::ErrorKind,
    path::{Component, Path, PathBuf},
};

use huxflux_kernel::{Error, Result};
use tokio::fs;

/// Paths on the machine. What is in none of these can't be seen.
#[derive(Clone, Debug, Default)]
pub struct Places {
    /// Left out if missing.
    pub read: Vec<PathBuf>,
    pub change: Vec<PathBuf>,
    /// Inside of a folder that may be changed, but could make other programs run code later.
    pub protect: Vec<Protected>,
    /// What the program finds at a path instead of what is there.
    pub instead: Vec<Instead>,
    /// Files that can only be read, but have to be locked by making a file next to them.
    pub locked: Vec<Locked>,
    /// Links in the user's home, and what they lead to. That has to be in one of the others.
    pub links: Vec<(PathBuf, PathBuf)>,
    /// Variables that lead to its folder for temporary files, besides `TMPDIR`.
    pub temporary: Vec<String>,
    pub on_mac: OnMac,
}

/// What takes the place of `instead` on a Mac, where nothing can be shown in place of something else. Refused anywhere
/// else, because there it would do nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OnMac {
    /// Can't be opened or changed, also where the folder around it can.
    pub closed: Vec<PathBuf>,
    /// May be changed by name, in a folder that stays closed. A `*` at the end of a name stands for any text.
    pub files: Vec<(PathBuf, String)>,
    /// Links that are already there and have to stay, in a folder that may be changed.
    pub links: Vec<PathBuf>,
}

/// Made if it is missing, because the program could make it otherwise.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Protected {
    pub path: PathBuf,
    /// Something without an effect. `None` for a folder.
    pub content: Option<&'static str>,
    /// It could make other programs run code, so the program ends if someone replaces it meanwhile.
    pub matters: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Locked {
    pub file: PathBuf,
    pub lock: PathBuf,
    /// Where a program writes what would replace the file. It is closed, so that this fails.
    pub draft: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Instead {
    pub at: PathBuf,
    pub source: PathBuf,
    pub change: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Mount {
    pub(crate) source: PathBuf,
    pub(crate) change: bool,
    /// Made for this program only, so nothing in it needs protection.
    pub(crate) own: bool,
    /// Left out if it is gone when the program starts.
    pub(crate) optional: bool,
}

impl Mount {
    pub(crate) fn new(source: PathBuf, change: bool) -> Self {
        Self { source, change, own: false, optional: false }
    }
}

/// By the path where the program finds it, with every folder before what is in it.
pub(crate) type Mounts = BTreeMap<PathBuf, Mount>;

impl Protected {
    /// Named as in a list of settings files: a folder ends with `/`.
    pub fn named(folder: &Path, name: &str) -> Self {
        let content = if name.ends_with('/') {
            None
        } else if Path::new(name).extension().is_some_and(|extension| extension == "json") {
            Some("{}\n")
        } else {
            Some("")
        };
        Self { path: folder.join(name.trim_end_matches('/')), content, matters: true }
    }

    /// Does nothing if it is there.
    pub async fn make(&self) -> Result<()> {
        if fs::try_exists(&self.path).await? {
            return Ok(());
        }
        let Some(content) = self.content else { return Ok(fs::create_dir_all(&self.path).await?) };
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder).await?;
        }
        Ok(fs::write(&self.path, content).await?)
    }
}

/// A folder that the user chose, as a full path. `private` are the folders that no program may see.
pub async fn chosen_folder(text: &str, home: &Path, private: &[PathBuf], change: bool) -> Result<PathBuf> {
    let refused = |why: &str| Error::invalid("folder_refused", format!("{text} can't be used: {why}"));
    let folder = match text.strip_prefix('~') {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None => PathBuf::from(text),
    };
    let is_plain = |part| matches!(part, Component::RootDir | Component::Normal(_));
    if !folder.is_absolute() || !folder.components().all(is_plain) {
        return Err(refused("write its full path, or start it with ~/."));
    }
    let folder: PathBuf = folder.components().collect();
    if private.iter().any(|private| private.starts_with(&folder) || folder.starts_with(private)) {
        return Err(refused("Huxflux keeps its own files there."));
    }
    if folder.parent().is_none() || home.starts_with(&folder) {
        return Err(refused("it holds everything of the user. Choose a folder in it."));
    }
    // Settings of other programs, which could make those run something.
    let first = folder.strip_prefix(home).ok().and_then(|rest| rest.components().next());
    let is_settings = |part: Component<'_>| {
        let name = part.as_os_str().to_string_lossy();
        name.starts_with('.') && name != ".cache" || name == "Library"
    };
    if change && first.is_some_and(is_settings) {
        return Err(refused("programs keep their settings there, so it can only be read."));
    }
    // An agent that works there could have made the link, to get at what it leads to.
    match fs::canonicalize(&folder).await {
        Ok(real) if real != folder => Err(refused("it is a link. Write the path it leads to.")),
        Err(error) if change || error.kind() != ErrorKind::NotFound => {
            Err(refused(if error.kind() == ErrorKind::NotFound {
                "it isn't there."
            } else {
                "it can't be opened."
            }))
        }
        _ => Ok(folder),
    }
}

/// `own` are paths that get a new, empty folder for this program.
pub(crate) async fn mounts(places: &Places, own: Vec<(PathBuf, PathBuf)>) -> Result<Mounts> {
    let mut mounts = Mounts::new();
    let real = |path: &PathBuf, change| (path.clone(), Mount::new(path.clone(), change));
    mounts.extend(own.into_iter().map(|(at, source)| (at, Mount { own: true, ..Mount::new(source, true) })));
    for path in &places.read {
        if fs::try_exists(path).await? {
            mounts.extend([real(path, false)]);
        }
    }
    mounts.extend(places.change.iter().map(|path| real(path, true)));
    for protected in &places.protect {
        let path = &protected.path;
        if places.change.iter().any(|change| change.starts_with(path) && change != path) {
            let text = format!("{} can't be changed by an agent.", path.display());
            return Err(Error::invalid("folder_refused", text));
        }
        without_links(&mounts, path).await?;
        protected.make().await?;
        mounts.extend([real(path, false)]);
    }
    for Instead { at, source, change } in &places.instead {
        mounts.insert(at.clone(), Mount::new(source.clone(), *change));
    }
    pin(&mut mounts);
    for path in mounts.keys() {
        without_links(&mounts, path).await?;
    }
    Ok(mounts)
}

/// What must stay in its place while the program runs, with the folders around it.
#[cfg(target_os = "linux")]
pub(crate) fn held(places: &Places, mounts: &Mounts) -> Vec<PathBuf> {
    let mut held = Vec::new();
    for Protected { path, .. } in places.protect.iter().filter(|protected| protected.matters) {
        held.push(path.clone());
        // The outermost can go: the program keeps the old one then.
        let mut folders = path.ancestors().skip(1).filter(|folder| mounts.contains_key(*folder)).peekable();
        while let Some(folder) = folders.next() {
            if folders.peek().is_some() {
                held.push(folder.to_owned());
            }
        }
    }
    held.sort_unstable();
    held.dedup();
    held
}

/// The nearest folder around `path` that has a mount.
fn around<'a>(mounts: &'a Mounts, path: &Path) -> Option<(&'a PathBuf, &'a Mount)> {
    path.ancestors().skip(1).find_map(|folder| mounts.get_key_value(folder))
}

/// The program gets a folder of its own in place of the one around each file, with what is in the real one. Returns
/// what to keep up to date in there, and where.
#[cfg(target_os = "linux")]
pub(crate) async fn give_locks(
    locked: &[Locked],
    mounts: &mut Mounts,
    scratch: &Path,
) -> Result<Vec<(PathBuf, PathBuf)>> {
    let mut copies = Vec::new();
    for (number, Locked { file, draft, .. }) in locked.iter().enumerate() {
        let (Some(folder), Some(name)) = (file.parent(), file.file_name()) else { continue };
        let (own, closed) = (scratch.join(format!("beside-{number}")), scratch.join("closed"));
        fs::create_dir_all(&own).await?;
        fs::create_dir_all(&closed).await?;
        let mut entries = fs::read_dir(folder).await?;
        while let Some(entry) = entries.next_entry().await? {
            let (path, kind) = (entry.path(), entry.file_type().await?);
            let is_lock = path.extension().is_some_and(|extension| extension == "lock");
            if path != *file && path != *draft && !is_lock && (kind.is_file() || kind.is_dir()) {
                let mount = Mount { optional: true, ..Mount::new(path.clone(), false) };
                mounts.entry(path).or_insert(mount);
            }
        }
        copies.push((file.clone(), own.join(name)));
        mounts.insert(folder.into(), Mount { own: true, ..Mount::new(own, true) });
        mounts.insert(draft.clone(), Mount::new(closed, false));
    }
    Ok(copies)
}

/// A folder can be moved away together with what is protected in it, and another put in its place. Not if it is a
/// mount itself.
fn pin(mounts: &mut Mounts) {
    let mut pins = Vec::new();
    for path in mounts.keys() {
        let Some((root, Mount { source, change: true, own: false, .. })) = around(mounts, path) else {
            continue;
        };
        for folder in path.ancestors().skip(1).take_while(|folder| folder != root) {
            let Ok(rest) = folder.strip_prefix(root) else { continue };
            pins.push((folder.to_owned(), Mount::new(source.join(rest), true)));
        }
    }
    for (path, mount) in pins {
        mounts.entry(path).or_insert(mount);
    }
}

/// An earlier program could have left a link there, to be given what it leads to.
async fn without_links(mounts: &Mounts, path: &Path) -> Result<()> {
    let Some((root, Mount { source, change: true, own: false, .. })) = around(mounts, path) else {
        return Ok(());
    };
    let mut part = source.clone();
    for name in path.strip_prefix(root).map_err(Error::internal)?.components() {
        part.push(name);
        match fs::symlink_metadata(&part).await {
            Ok(data) if data.is_symlink() => {
                let text = format!(
                    "{} is a link, so it can't be protected. Put what it leads to there.",
                    part.display()
                );
                return Err(Error::conflict("folder_is_link", text));
            }
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn listed(mounts: &Mounts, root: &Path) -> Vec<(String, bool)> {
        let name = |path: &Path| path.strip_prefix(root).unwrap().to_string_lossy().into_owned();
        mounts.iter().map(|(path, mount)| (name(path), mount.change)).collect()
    }

    #[tokio::test]
    async fn every_folder_around_something_protected_is_held_in_place() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path();
        fs::create_dir(root.join("work")).await.unwrap();
        let places = Places {
            change: vec![root.join("work")],
            protect: vec![Protected::named(root, "work/a/b/hooks/"), Protected::named(root, "work/x.json")],
            ..Places::default()
        };
        let made = mounts(&places, Vec::new()).await.unwrap();
        let expected = [
            ("work", true),
            ("work/a", true),
            ("work/a/b", true),
            ("work/a/b/hooks", false),
            ("work/x.json", false),
        ];
        assert_eq!(listed(&made, root), expected.map(|(name, change)| (name.to_owned(), change)));
        assert_eq!(fs::read_to_string(root.join("work/x.json")).await.unwrap(), "{}\n");
        assert!(root.join("work/a/b/hooks").is_dir());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_link_that_an_agent_left_is_not_followed() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        fs::create_dir_all(root.join("work")).await.unwrap();
        fs::create_dir_all(root.join("secret")).await.unwrap();
        fs::symlink(root.join("secret"), root.join("work/a")).await.unwrap();
        let places = Places {
            change: vec![root.join("work")],
            protect: vec![Protected::named(&root, "work/a/hooks/")],
            ..Places::default()
        };
        assert_eq!(mounts(&places, Vec::new()).await.unwrap_err().code(), "folder_is_link");
        assert!(!root.join("secret/hooks").exists());
        let link = root.join("work/a");
        for change in [true, false] {
            let error = chosen_folder(link.to_str().unwrap(), &root, &[], change).await.unwrap_err();
            assert!(error.message().contains("link"), "{error}");
        }
    }

    #[tokio::test]
    async fn folders_that_would_give_everything_are_refused() {
        let folder = tempfile::tempdir().unwrap();
        let home = folder.path().canonicalize().unwrap();
        for name in ["code/app", ".ssh", ".cache", ".huxflux/runner", "Library"] {
            fs::create_dir_all(home.join(name)).await.unwrap();
        }
        let private = [home.join(".huxflux")];
        for (text, read, change) in [
            ("~/code/app", true, true),
            ("~/.cache", true, true),
            ("~/.ssh", true, false),
            ("~/Library", true, false),
            ("~/missing", true, false),
            ("~", false, false),
            ("/", false, false),
            ("~/.huxflux/runner", false, false),
            ("~/code/../.huxflux", false, false),
            ("code", false, false),
        ] {
            assert_eq!(chosen_folder(text, &home, &private, false).await.is_ok(), read, "read {text}");
            assert_eq!(chosen_folder(text, &home, &private, true).await.is_ok(), change, "change {text}");
        }
        let above = home.parent().unwrap().to_str().unwrap();
        assert!(chosen_folder(above, &home, &private, false).await.is_err());
    }
}
