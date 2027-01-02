//! A secret outside the database, for when the database or its key is what is broken.
#![expect(clippy::disallowed_methods, reason = "one small file, and callers run this where it may block")]

use std::{
    fs,
    io::{ErrorKind, Write},
    path::PathBuf,
};

use anyhow::Context;

use crate::vault::{Vault, key_file, make, private_file, read};

const PLACE: &str = "file";

/// Encrypted, with its own key next to it, as the database has one.
#[derive(Clone, Debug)]
pub struct SealedFile {
    path: PathBuf,
}

impl SealedFile {
    pub const fn new(path: PathBuf) -> Self {
        Self { path }
    }

    /// Makes another key if the one that is there can't be used. What was sealed with it is replaced anyway.
    pub fn write(&self, text: &str) -> anyhow::Result<()> {
        let key_file = key_file(&self.path);
        let key = if let Ok(Some(key)) = read(&key_file) {
            key
        } else {
            fs::remove_file(&key_file).or_else(|error| match error.kind() {
                ErrorKind::NotFound => Ok(()),
                _ => Err(error),
            })?;
            make(&key_file)?
        };
        let sealed = Vault::new(&key)?.seal(text, PLACE)?;
        let new = self.path.with_extension("new");
        fs::remove_file(&new).ok();
        let mut file = private_file(&new).with_context(|| format!("write {}", new.display()))?;
        file.write_all(sealed.as_bytes())?;
        file.sync_all()?;
        Ok(fs::rename(&new, &self.path)?)
    }

    /// `None` if nothing was written yet.
    pub fn read(&self) -> anyhow::Result<Option<String>> {
        let sealed = match fs::read_to_string(&self.path) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            sealed => sealed?,
        };
        let key = read(&key_file(&self.path))?.context("its key is missing")?;
        Ok(Some(Vault::new(&key)?.unseal(&sealed, PLACE)?))
    }
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    #[test]
    fn it_can_be_read_only_with_its_key() {
        let folder = TempDir::new().unwrap();
        let path = folder.path().join("alarm.sealed");
        let file = SealedFile::new(path.clone());
        assert_eq!(file.read().unwrap(), None);
        for text in ["planted", "planted again"] {
            file.write(text).unwrap();
            assert_eq!(file.read().unwrap().as_deref(), Some(text));
        }
        assert!(!fs::read_to_string(&path).unwrap().contains("planted"));
        #[cfg(unix)]
        for file in fs::read_dir(folder.path()).unwrap() {
            let mode =
                std::os::unix::fs::PermissionsExt::mode(&file.unwrap().metadata().unwrap().permissions());
            assert_eq!(mode & 0o777, 0o600);
        }
        fs::write(key_file(&path), "broken").unwrap();
        assert!(file.read().is_err());
        file.write("new").unwrap();
        assert_eq!(file.read().unwrap().as_deref(), Some("new"));
        fs::remove_file(key_file(&path)).unwrap();
        assert!(file.read().is_err());
    }
}
