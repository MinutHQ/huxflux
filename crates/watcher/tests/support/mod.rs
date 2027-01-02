use std::path::PathBuf;

use tempfile::TempDir;

pub(crate) fn place() -> (TempDir, PathBuf) {
    let top = tempfile::tempdir().unwrap();
    let path = top.path().canonicalize().unwrap();
    (top, path)
}
