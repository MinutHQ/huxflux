use std::{
    fs::{File, OpenOptions},
    io::{self, Read},
    path::Path,
};

use flate2::read::GzDecoder;
use huxflux_kernel::{Error, Result};
use tar::{Archive, EntryType};

/// What a version consists of.
pub(crate) const PROGRAMS: [&str; 2] = ["huxflux", "hux"];
const LARGEST_PROGRAM: u64 = 1024 * 1024 * 1024;

/// Takes only the programs out, whatever else is in there.
#[expect(clippy::disallowed_methods, reason = "it blocks anyway, and its caller knows")]
pub(crate) fn unpack(archive: &Path, to: &Path) -> Result<()> {
    let mut archive = Archive::new(GzDecoder::new(File::open(archive)?));
    let mut missing = PROGRAMS.to_vec();
    for entry in archive.entries().map_err(|error| unreadable(&error))? {
        let entry = entry.map_err(|error| unreadable(&error))?;
        let path = entry.path().map_err(|error| unreadable(&error))?.into_owned();
        let Some(at) =
            missing.iter().position(|name| path.strip_prefix("./").unwrap_or(&path) == Path::new(name))
        else {
            continue;
        };
        if entry.header().entry_type() != EntryType::Regular || entry.size() > LARGEST_PROGRAM {
            return Err(Error::conflict("update_unreadable", "The update has something else for a program."));
        }
        let name = missing.swap_remove(at);
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o755);
        let mut file = options.open(to.join(name))?;
        io::copy(&mut entry.take(LARGEST_PROGRAM), &mut file)?;
        // It is used after the next start of the computer too, which can come at any moment.
        file.sync_all()?;
    }
    match missing.first() {
        None => Ok(()),
        Some(name) => Err(Error::conflict("update_unreadable", format!("The update has no {name}."))),
    }
}

fn unreadable(error: &io::Error) -> Error {
    tracing::debug!("an update can't be read: {error}");
    Error::conflict("update_unreadable", "The update is damaged.")
}
