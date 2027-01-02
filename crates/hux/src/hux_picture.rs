//! Saves a picture from here and not from the runner, so that it ends up only where the agent itself may write.

use std::{
    env::temp_dir,
    fs::OpenOptions,
    io::{self, ErrorKind, Write},
    path::{Path, PathBuf},
};

use base64::{Engine, prelude::BASE64_STANDARD};

const MOST: u32 = 10_000;

pub(crate) fn save(picture: &str) -> io::Result<PathBuf> {
    save_in(&temp_dir(), picture)
}

fn save_in(folder: &Path, picture: &str) -> io::Result<PathBuf> {
    let content = BASE64_STANDARD.decode(picture).map_err(io::Error::other)?;
    for number in 1..MOST {
        let path = folder.join(format!("page-{number}.png"));
        // Never over something that is there, also not through a link.
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut file) => return file.write_all(&content).map(|()| path),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::other("there are too many already"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[expect(clippy::disallowed_methods, reason = "a small program of its own, not part of a server")]
    fn a_picture_never_replaces_a_file() {
        let folder = tempfile::tempdir().unwrap();
        let at = |name: &str| folder.path().join(name);
        std::fs::write(at("page-1.png"), "mine").unwrap();
        assert_eq!(save_in(folder.path(), "aGk=").unwrap(), at("page-2.png"));
        assert_eq!(save_in(folder.path(), "aGk=").unwrap(), at("page-3.png"));
        assert_eq!(std::fs::read_to_string(at("page-1.png")).unwrap(), "mine");
        assert_eq!(std::fs::read_to_string(at("page-2.png")).unwrap(), "hi");
        assert!(save_in(folder.path(), "not base64").is_err());
        assert!(!at("page-4.png").exists());
    }
}
