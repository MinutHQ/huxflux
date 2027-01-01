//! What ends the programs of a restricted process on a Mac, also those that detached themselves. `hux` waits inside for
//! the end of a pipe, which comes when this is dropped or this process ends.

use std::path::Path;

use huxflux_hux::Keeper;
use huxflux_kernel::Result;

/// The open end of the pipe.
pub(crate) struct Held {
    #[cfg(unix)]
    _pipe: std::fs::File,
}

#[cfg(unix)]
pub(crate) fn hold(pipe: &Path) -> Result<(Held, Keeper)> {
    use rustix::fs::{CWD, Mode, OFlags, mkfifoat, open};

    mkfifoat(CWD, pipe, Mode::RUSR | Mode::WUSR).map_err(std::io::Error::from)?;
    // To read as well, or this would wait for a reader.
    let held = open(pipe, OFlags::RDWR | OFlags::CLOEXEC, Mode::empty()).map_err(std::io::Error::from)?;
    let keeper = Keeper { pipe: pipe.to_string_lossy().into_owned(), outside: std::process::id() };
    Ok((Held { _pipe: held.into() }, keeper))
}

#[cfg(not(unix))]
pub(crate) fn hold(_: &Path) -> Result<(Held, Keeper)> {
    Err(std::io::Error::from(std::io::ErrorKind::Unsupported).into())
}
