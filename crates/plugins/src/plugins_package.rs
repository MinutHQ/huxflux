//! Copies a plugin into the hub's own folder, so that what the user approves is what runs.

#![expect(clippy::disallowed_methods, reason = "all of it runs on a thread for blocking work")]

use std::{
    ffi::OsStr,
    fs::{self, File},
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
};

use flate2::read::GzDecoder;
use huxflux_kernel::{Error, Result};

use crate::plugins_manifest::Manifest;

const MANIFEST: &str = "plugin.toml";
const MAX_MANIFEST: u64 = 256 * 1024;
const MAX_FILES: usize = 50_000;
const MAX_SIZE: u64 = 500 * 1024 * 1024;

fn invalid(text: impl Into<String>) -> Error {
    Error::invalid("invalid_plugin", text)
}

/// Counts what was copied, so that a wrong folder or a harmful archive can't fill the disk.
#[derive(Default)]
struct Total {
    files: usize,
    size: u64,
}

impl Total {
    fn add(&mut self, size: u64) -> Result<()> {
        self.files += 1;
        self.size = self.size.saturating_add(size);
        if self.files > MAX_FILES || self.size > MAX_SIZE {
            let text = format!("A plugin can have {MAX_FILES} files with {} MB.", MAX_SIZE / 1024 / 1024);
            return Err(Error::invalid("plugin_too_large", text));
        }
        Ok(())
    }
}

/// `to` must not exist. Nothing of the plugin runs, and what isn't its own is left where it is.
pub(crate) fn copy(from: &str, home: &Path, to: &Path) -> Result<Manifest> {
    let missing = |_| invalid(format!("There is nothing at {from} that the hub can read."));
    let source = Path::new(from);
    if !source.is_absolute() {
        return Err(invalid("Write the full path of the plugin's folder or archive."));
    }
    let source = fs::canonicalize(source).map_err(missing)?;
    if home.starts_with(&source) || source.starts_with(home) {
        return Err(invalid("The hub keeps its own files there."));
    }
    let mut total = Total::default();
    if source.is_dir() {
        manifest(&source)?;
        copy_folder(&source, to, &mut total)?;
    } else {
        let file = File::open(&source).map_err(missing)?;
        unpack(file, to, &mut total)?;
    }
    manifest(to)
}

fn manifest(folder: &Path) -> Result<Manifest> {
    let path = folder.join(MANIFEST);
    let about = match fs::symlink_metadata(&path) {
        Ok(about) if about.is_file() && about.len() <= MAX_MANIFEST => about,
        Ok(_) => return Err(invalid(format!("{MANIFEST} must be a file of at most {MAX_MANIFEST} bytes."))),
        Err(_) => return Err(invalid(format!("There is no {MANIFEST} in it."))),
    };
    let mut text = String::with_capacity(usize::try_from(about.len())?);
    File::open(path)?
        .take(MAX_MANIFEST)
        .read_to_string(&mut text)
        .map_err(|_| invalid(format!("{MANIFEST} is not text.")))?;
    Manifest::parse(&text)
}

fn copy_folder(from: &Path, to: &Path, total: &mut Total) -> Result<()> {
    fs::create_dir_all(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        let about = fs::symlink_metadata(&source)?;
        if about.is_dir() {
            copy_folder(&source, &target, total)?;
        } else if about.is_symlink() {
            total.add(0)?;
            link(&fs::read_link(&source)?, &target)?;
        } else if about.is_file() {
            total.add(about.len())?;
            fs::copy(&source, &target)?;
        } else {
            return Err(invalid(format!("{} is neither a file nor a folder.", source.display())));
        }
    }
    Ok(())
}

/// Copied as it is and never followed here. The plugin itself can only follow it to what it may reach.
#[cfg(unix)]
fn link(to: &Path, at: &Path) -> Result<()> {
    Ok(std::os::unix::fs::symlink(to, at)?)
}

#[cfg(not(unix))]
fn link(_: &Path, at: &Path) -> Result<()> {
    Err(invalid(format!("{} is a link, which doesn't work on this computer.", at.display())))
}

fn unpack(archive: File, to: &Path, total: &mut Total) -> Result<()> {
    let broken = |_| invalid("This is neither a folder nor a complete .tar.gz file.");
    // One byte more shows that there is more.
    let mut archive = tar::Archive::new(GzDecoder::new(archive).take(MAX_SIZE + 1));
    archive.set_preserve_mtime(false);
    let own = to.with_extension("new");
    fs::create_dir_all(&own)?;
    let result = (|| {
        for entry in archive.entries().map_err(broken)? {
            let mut entry = entry.map_err(broken)?;
            let kind = entry.header().entry_type();
            if kind.is_pax_global_extensions() {
                continue;
            }
            if !(kind.is_file() || kind.is_dir() || kind.is_symlink()) {
                return Err(invalid("The archive has something in it that is neither a file nor a folder."));
            }
            total.add(entry.size())?;
            // Refuses everything that would end up outside, also through a link.
            match entry.unpack_in(&own) {
                Ok(true) => {}
                Ok(false) => return Err(invalid("The archive has files that belong somewhere else.")),
                Err(error) if error.kind() == ErrorKind::StorageFull => return Err(error.into()),
                Err(_) => return Err(invalid("The archive can't be unpacked.")),
            }
        }
        Ok(fs::rename(root(&own)?, to)?)
    })();
    // Moved away if it worked, and otherwise worth nothing.
    fs::remove_dir_all(&own).ok();
    result
}

/// Many archives have everything in one folder.
fn root(folder: &Path) -> Result<PathBuf> {
    if folder.join(MANIFEST).exists() {
        return Ok(folder.into());
    }
    let entries = fs::read_dir(folder)?.collect::<std::io::Result<Vec<_>>>()?;
    match entries.as_slice() {
        [only] if only.file_type()?.is_dir() => Ok(only.path()),
        _ => Err(invalid(format!("There is no {MANIFEST} in it."))),
    }
}

/// Deletes the folders below `plugins` that nothing uses. `used` has the copies of each plugin.
pub(crate) fn sweep(plugins: &Path, used: &std::collections::BTreeMap<String, Vec<String>>) -> Result<()> {
    let entries = |folder: &Path| -> Result<Vec<_>> {
        match fs::read_dir(folder) {
            Ok(entries) => Ok(entries.collect::<std::io::Result<Vec<_>>>()?),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error.into()),
        }
    };
    let copies: Vec<_> = used.values().flatten().map(OsStr::new).collect();
    for entry in entries(&plugins.join("copies"))? {
        if !copies.contains(&entry.file_name().as_os_str()) {
            fs::remove_dir_all(entry.path())?;
        }
    }
    for entry in entries(&plugins.join("data"))? {
        if !used.keys().any(|id| entry.file_name() == OsStr::new(id)) {
            fs::remove_dir_all(entry.path())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use flate2::{Compression, write::GzEncoder};
    use tempfile::TempDir;

    use super::*;

    const GOOD: &str =
        "id = \"acme.a\"\nname = \"A\"\nversion = \"1\"\nprotocol = 1\nserver.command = [\"./a\"]";

    struct Place {
        _folder: TempDir,
        root: PathBuf,
    }

    impl Place {
        fn new() -> Self {
            let folder = tempfile::tempdir().unwrap();
            let root = folder.path().canonicalize().unwrap();
            fs::create_dir_all(root.join("hub/plugins/copies")).unwrap();
            fs::create_dir_all(root.join("a/lib")).unwrap();
            fs::write(root.join("a/plugin.toml"), GOOD).unwrap();
            fs::write(root.join("a/lib/x"), "x").unwrap();
            Self { _folder: folder, root }
        }

        fn copy(&self, from: &str) -> Result<Manifest, String> {
            let from = self.root.join(from);
            let copied = copy(from.to_str().unwrap(), &self.root.join("hub"), &self.to());
            copied.map_err(|error| error.message().into())
        }

        fn to(&self) -> PathBuf {
            self.root.join("hub/plugins/copies/one")
        }

        /// An archive of entries with a path, a kind and a content, or what a link leads to.
        fn archive(&self, entries: &[(&str, tar::EntryType, &str)]) {
            let file = File::create(self.root.join("a.tar.gz")).unwrap();
            let mut builder = tar::Builder::new(GzEncoder::new(file, Compression::fast()));
            for (path, kind, content) in entries {
                let mut header = tar::Header::new_ustar();
                header.as_ustar_mut().unwrap().name[..path.len()].copy_from_slice(path.as_bytes());
                header.set_entry_type(*kind);
                header.set_mode(0o755);
                let data = if kind.is_file() { content.as_bytes() } else { &[] };
                if !kind.is_file() {
                    header.set_link_name_literal(content).unwrap();
                }
                header.set_size(data.len() as u64);
                header.set_cksum();
                builder.append(&header, data).unwrap();
            }
            builder.into_inner().unwrap().finish().unwrap();
        }
    }

    #[test]
    fn later_changes_to_a_folder_do_not_reach_the_copy() {
        let place = Place::new();
        std::os::unix::fs::symlink("lib/x", place.root.join("a/link")).unwrap();
        assert_eq!(place.copy("a").unwrap().id.as_str(), "acme.a");
        fs::write(place.root.join("a/lib/x"), "changed later").unwrap();
        assert_eq!(fs::read_to_string(place.to().join("link")).unwrap(), "x");
    }

    #[test]
    fn what_is_not_a_plugin_is_refused() {
        let place = Place::new();
        fs::write(place.root.join("text"), "text").unwrap();
        fs::create_dir(place.root.join("empty")).unwrap();
        fs::create_dir(place.root.join("linked")).unwrap();
        std::os::unix::fs::symlink(place.root.join("a/plugin.toml"), place.root.join("linked/plugin.toml"))
            .unwrap();
        for (from, why) in [
            ("nothing", "There is nothing at"),
            ("text", "neither a folder nor a complete"),
            ("empty", "There is no plugin.toml"),
            ("linked", "must be a file"),
            ("hub", "own files"),
            ("", "own files"),
        ] {
            let error = place.copy(from).unwrap_err();
            assert!(error.contains(why), "{from}: {error}");
        }
        let relative = copy("a", &place.root.join("hub"), &place.to()).unwrap_err();
        assert!(relative.message().contains("full path"));
    }

    #[test]
    fn an_archive_works_with_and_without_a_folder_around_it() {
        use tar::EntryType::{Directory, Regular, Symlink};
        for start in ["", "a-1.0/"] {
            let place = Place::new();
            let (manifest, link) = (format!("{start}plugin.toml"), format!("{start}b"));
            let mut entries = vec![(manifest.as_str(), Regular, GOOD), (&link, Symlink, "plugin.toml")];
            if !start.is_empty() {
                entries.insert(0, (start, Directory, ""));
            }
            place.archive(&entries);
            assert_eq!(place.copy("a.tar.gz").unwrap().name, "A");
            assert_eq!(fs::read_to_string(place.to().join("b")).unwrap(), GOOD);
        }
    }

    #[test]
    fn an_archive_can_not_write_anywhere_else() {
        use tar::EntryType::{Fifo, Link, Regular, Symlink};
        let place = Place::new();
        let outside = place.root.join("outside");
        fs::create_dir(&outside).unwrap();
        let to = outside.to_str().unwrap();
        let manifest = ("plugin.toml", Regular, GOOD);
        for bad in [
            vec![manifest, ("../../../../outside/x", Regular, "x")],
            vec![manifest, ("a/../../../../../outside/x", Regular, "x")],
            vec![manifest, ("door", Symlink, to), ("door/x", Regular, "x")],
            vec![manifest, ("x", Link, "../../../../a/lib/x")],
            vec![manifest, ("x", Fifo, "")],
        ] {
            place.archive(&bad);
            let error = place.copy("a.tar.gz").unwrap_err();
            assert!(error.contains("archive"), "{error}");
            assert_eq!(fs::read_dir(&outside).unwrap().count(), 0, "{bad:?}");
            assert!(!place.to().exists() && !place.to().with_extension("new").exists());
        }
    }

    #[test]
    fn a_huge_plugin_does_not_fill_the_disk() {
        let mut total = Total::default();
        assert!(total.add(MAX_SIZE).is_ok());
        assert_eq!(total.add(1).unwrap_err().code(), "plugin_too_large");
        let mut many = Total { files: MAX_FILES - 1, size: 0 };
        assert!(many.add(0).is_ok() && many.add(0).is_err());
    }

    #[test]
    fn only_what_nothing_uses_is_deleted() {
        let place = Place::new();
        let plugins = place.root.join("hub/plugins");
        for folder in ["copies/one", "copies/old", "data/acme.a", "data/acme.gone"] {
            fs::create_dir_all(plugins.join(folder)).unwrap();
        }
        sweep(&plugins, &[("acme.a".into(), vec!["one".into()])].into()).unwrap();
        let left = |name: &str| plugins.join(name).exists();
        assert!(left("copies/one") && left("data/acme.a") && !left("copies/old") && !left("data/acme.gone"));
        sweep(&plugins.join("missing"), &std::collections::BTreeMap::new()).unwrap();
    }
}
