use std::{collections::BTreeSet, fmt};

use crate::{Code, Limits, Manifest};

/// What a server does with a version that arrives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Push {
    Save,
    /// The same as the current one, such as when the answer was lost. A success that changes nothing.
    Same,
    /// Someone else was faster. Nothing changes.
    Conflict,
}

pub fn next_version(current: &str, based_on: Option<&str>, new: &str) -> Push {
    if new == current {
        Push::Same
    } else if based_on == Some(current) {
        Push::Save
    } else {
        Push::Conflict
    }
}

/// Why a manifest can't become a version yet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Obstacle {
    /// The hashes of files that have to be sent first.
    Missing(Vec<String>),
    /// The path of a file that has another size than the manifest says.
    Size(String),
    TooManyFiles,
    TooLarge,
}

impl Obstacle {
    pub fn code(&self) -> Code {
        match self {
            Self::Missing(_) => Code::MissingFiles,
            Self::Size(_) => Code::Invalid,
            Self::TooManyFiles | Self::TooLarge => Code::TooLarge,
        }
    }
}

impl fmt::Display for Obstacle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(hashes) => write!(f, "{} of the files have to be sent first.", hashes.len()),
            Self::Size(path) => write!(f, "{path} has another size than the manifest says."),
            Self::TooManyFiles => f.write_str("It has too many files."),
            Self::TooLarge => f.write_str("It is too large."),
        }
    }
}

impl Limits {
    /// Works without any of the files, so ask it before they are sent. `json` is the manifest as it is sent.
    pub fn check(&self, manifest: &Manifest, json: &str) -> Result<(), Obstacle> {
        if manifest.files.len() > usize::try_from(self.files).unwrap_or(usize::MAX) {
            return Err(Obstacle::TooManyFiles);
        }
        let is_large = |size| size > self.file_bytes;
        let is_long = json.len() as u64 > self.manifest_bytes;
        if is_long
            || manifest.size() > self.version_bytes
            || manifest.files.iter().any(|file| is_large(file.size))
        {
            return Err(Obstacle::TooLarge);
        }
        Ok(())
    }
}

/// `size_of` says how large a file is, if this person has sent it or can read it. Otherwise it is missing, so that
/// nobody finds out which files others have.
pub fn check_files<E>(
    manifest: &Manifest,
    mut size_of: impl FnMut(&str) -> Result<Option<u64>, E>,
) -> Result<Result<(), Obstacle>, E> {
    let mut missing = BTreeSet::new();
    for file in &manifest.files {
        match size_of(&file.sha256)? {
            None => {
                missing.insert(file.sha256.clone());
            }
            Some(size) if size != file.size => return Ok(Err(Obstacle::Size(file.path.clone()))),
            Some(_) => {}
        }
    }
    Ok(if missing.is_empty() { Ok(()) } else { Err(Obstacle::Missing(missing.into_iter().collect())) })
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use super::*;
    use crate::{FORMAT, PackedFile};

    fn manifest(files: &[(&str, &str, u64)]) -> Manifest {
        let file = |(path, letter, size): &(&str, &str, u64)| PackedFile {
            path: (*path).into(),
            media_type: "text/plain".into(),
            size: *size,
            sha256: letter.repeat(64),
        };
        Manifest {
            format: FORMAT,
            kind: "file".into(),
            title: "a".into(),
            entry: "a".into(),
            files: files.iter().map(file).collect(),
            text: "a".into(),
            preview: None,
            network: Vec::new(),
            made_by: None,
            data: None,
            more: serde_json::Map::new(),
        }
    }

    #[test]
    fn a_new_version_needs_the_current_one_as_its_base() {
        for (current, based_on, new, expected) in [
            ("1", Some("1"), "2", Push::Save),
            ("2", Some("1"), "3", Push::Conflict),
            ("1", None, "2", Push::Conflict),
            ("2", Some("1"), "2", Push::Same),
            ("2", None, "2", Push::Same),
        ] {
            assert_eq!(next_version(current, based_on, new), expected, "{current} {based_on:?} {new}");
        }
    }

    #[test]
    fn a_version_is_complete_or_not_saved() {
        let version = manifest(&[("a", "a", 1), ("b", "b", 2), ("c", "b", 2)]);
        let check = |known: fn(&str) -> Option<u64>| {
            check_files(&version, |hash| Ok::<_, Infallible>(known(hash))).unwrap()
        };
        assert_eq!(check(|hash| Some(if hash.starts_with('a') { 1 } else { 2 })), Ok(()));
        let missing = check(|hash| hash.starts_with('a').then_some(1)).unwrap_err();
        assert_eq!(missing, Obstacle::Missing(vec!["b".repeat(64)]), "each is named once");
        assert_eq!(check(|_| Some(1)), Err(Obstacle::Size("b".into())));
    }

    #[test]
    fn a_server_can_say_no_before_anything_is_sent() {
        let limits = Limits { file_bytes: 4, version_bytes: 6, files: 2, ..Limits::default() };
        let check = |files: &[(&str, &str, u64)]| limits.check(&manifest(files), "{}");
        assert_eq!(check(&[("a", "a", 4), ("b", "b", 2)]), Ok(()));
        assert_eq!(check(&[("a", "a", 5)]), Err(Obstacle::TooLarge));
        assert_eq!(check(&[("a", "a", 4), ("b", "b", 3)]), Err(Obstacle::TooLarge));
        assert_eq!(check(&[("a", "a", 1), ("b", "b", 1), ("c", "c", 1)]), Err(Obstacle::TooManyFiles));
        let limits = Limits { manifest_bytes: 1, ..limits };
        assert_eq!(limits.check(&manifest(&[("a", "a", 1)]), "{}"), Err(Obstacle::TooLarge));
    }
}
