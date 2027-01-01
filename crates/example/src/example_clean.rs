//! Keeps the developer's own settings, logins and data out of the example, and the example out of them.

use std::{
    env,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
};

use tempfile::TempDir;

use crate::example_repositories;

/// Set once this program runs in a folder of its own.
const FOLDER: &str = "HUXFLUX_EXAMPLE_FOLDER";
/// In that folder, instead of the developer's own.
pub(crate) const HOME: &str = "home";

/// Deleted with everything in it when the program ends.
pub(crate) struct Folder(PathBuf);

impl Folder {
    pub(crate) fn path(&self) -> &Path {
        &self.0
    }

    /// As at the start.
    pub(crate) fn empty(&self) -> std::io::Result<()> {
        std::fs::remove_dir_all(&self.0)?;
        std::fs::create_dir_all(self.0.join(HOME))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        std::fs::remove_dir_all(&self.0).ok();
    }
}

/// macOS has links in this path, and agents see where they are in fact.
fn temporary() -> std::io::Result<PathBuf> {
    env::temp_dir().canonicalize()
}

pub(crate) fn folder() -> anyhow::Result<Option<Folder>> {
    let Some(folder) = env::var_os(FOLDER).map(PathBuf::from) else { return Ok(None) };
    anyhow::ensure!(folder.starts_with(temporary()?), "{FOLDER} is not for you to set");
    Ok(Some(Folder(folder)))
}

/// Becomes the same program with an almost empty environment. Returns only if that fails.
pub(crate) fn start_again() -> anyhow::Result<()> {
    let folder = TempDir::with_prefix_in("huxflux-example-", temporary()?)?.keep();
    let home = folder.join(HOME);
    std::fs::create_dir(&home)?;
    let mut again = Command::new(env::current_exe()?);
    again.args(env::args_os().skip(1)).env_clear();
    for name in ["PATH", "TMPDIR"] {
        again.envs(env::var_os(name).map(|value| (name, value)));
    }
    again.envs(example_repositories::SURROUNDINGS);
    Err(again.env("HOME", home).env(FOLDER, folder).exec().into())
}
