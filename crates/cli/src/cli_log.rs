//! Where the program writes what happens if nobody sees it: one file, and the one before it.

use std::{
    fs::{self, File, OpenOptions},
    io::{self, IsTerminal, Write, stderr},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
};

use anyhow::Context;
use tokio::io::{AsyncRead, AsyncReadExt};
use tracing_subscriber::EnvFilter;

use crate::cli_crashes::LastLines;

/// Of each of the two files.
const MOST: u64 = 10 * 1024 * 1024;

/// Copies write to the same file.
#[derive(Clone)]
pub(crate) struct Log {
    /// Missing if it can't be written.
    file: Arc<Mutex<Option<LogFile>>>,
    /// Also to the standard error, where the user sees it.
    is_shown: bool,
}

struct LogFile {
    path: PathBuf,
    earlier: PathBuf,
    file: File,
    size: u64,
    most: u64,
}

pub(crate) fn path(home: &Path) -> PathBuf {
    home.join("logs/huxflux.log")
}

/// Writes everything to the standard error, and to a file if there is one. If nobody sees the standard error,
/// that file is a must.
pub(crate) fn begin(filter: EnvFilter, file: Option<&Path>, is_shown: bool) -> anyhow::Result<Option<Log>> {
    let format = tracing_subscriber::fmt().with_env_filter(filter);
    let Some(path) = file else {
        format.with_ansi(stderr().is_terminal()).with_writer(stderr).init();
        return Ok(None);
    };
    let (file, problem) = match LogFile::open(path.into(), MOST) {
        Ok(file) => (Some(file), None),
        Err(error) if is_shown => (None, Some(error)),
        Err(error) => return Err(error).with_context(|| format!("write {}", path.display())),
    };
    let log = Log { file: Arc::new(Mutex::new(file)), is_shown };
    let writer = log.clone();
    format.with_ansi(false).with_writer(move || writer.clone()).init();
    if let Some(problem) = problem {
        tracing::warn!("nothing is written to {}: {problem}", path.display());
    }
    Ok(Some(log))
}

impl Log {
    /// Copies what another process says, until it ends.
    pub(crate) async fn take(mut self, mut from: impl AsyncRead + Unpin, last: LastLines) {
        let mut part = vec![0; 16 * 1024];
        while let Ok(size @ 1..) = from.read(&mut part).await {
            let said = part.get(..size).unwrap_or_default();
            last.add(said);
            // Without room on the disk, working is still better than logging.
            self.write_all(said).ok();
        }
    }
}

impl Write for Log {
    fn write(&mut self, content: &[u8]) -> io::Result<usize> {
        if self.is_shown {
            // The terminal can be gone.
            stderr().write_all(content).ok();
        }
        match &mut *self.file.lock().unwrap_or_else(PoisonError::into_inner) {
            // All of it, or what is left would be shown twice.
            Some(file) => file.write_all(content).map(|()| content.len()),
            None => Ok(content.len()),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.lock().unwrap_or_else(PoisonError::into_inner).as_mut().map_or(Ok(()), LogFile::flush)
    }
}

#[expect(clippy::disallowed_methods, reason = "a log is written where it happens, as to the standard error")]
impl LogFile {
    fn open(path: PathBuf, most: u64) -> io::Result<Self> {
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder)?;
        }
        let file = append(&path)?;
        let size = file.metadata()?.len();
        Ok(Self { earlier: path.with_extension("earlier.log"), path, file, size, most })
    }

    fn begin_another(&mut self) -> io::Result<()> {
        fs::rename(&self.path, &self.earlier)?;
        self.file = append(&self.path)?;
        self.size = 0;
        Ok(())
    }
}

/// Only for this user, because paths and names are in there.
fn append(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.create(true).append(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

impl Write for LogFile {
    fn write(&mut self, content: &[u8]) -> io::Result<usize> {
        if self.size > 0 && self.size + content.len() as u64 > self.most {
            self.begin_another()?;
        }
        let written = self.file.write(content)?;
        self.size += written as u64;
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

#[cfg(test)]
#[expect(clippy::disallowed_methods, reason = "short test helpers")]
mod tests {
    use super::*;

    #[tokio::test]
    async fn only_the_end_is_kept_also_after_a_restart() {
        let home = tempfile::tempdir().unwrap();
        let path = path(home.path());
        for round in 0..5 {
            let file = LogFile::open(path.clone(), 100).unwrap();
            let log = Log { file: Arc::new(Mutex::new(Some(file))), is_shown: false };
            for line in 0..30 {
                log.clone()
                    .take(format!("{round}-{line:02} 345678\n").as_bytes(), LastLines::default())
                    .await;
            }
        }
        let (now, before) = (fs::read_to_string(&path).unwrap(), path.with_extension("earlier.log"));
        let before = fs::read_to_string(before).unwrap();
        assert!(now.len() <= 100 && before.len() <= 100, "{} {}", now.len(), before.len());
        assert!(now.ends_with("4-29 345678\n"), "{now}");
        let all = before + &now;
        let lines: Vec<_> = all.lines().collect();
        assert!(lines.len() > 7 && lines.is_sorted(), "nothing is missing in between: {all}");
        assert_eq!(fs::read_dir(path.parent().unwrap()).unwrap().count(), 2);
        #[cfg(unix)]
        {
            let mode = std::os::unix::fs::PermissionsExt::mode(&fs::metadata(&path).unwrap().permissions());
            assert_eq!(mode & 0o777, 0o600);
        }
    }
}
