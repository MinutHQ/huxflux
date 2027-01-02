use std::collections::BTreeSet;

use huxflux_commonartifacts::{PackedFile, media_type};
use huxflux_files::StoredFile;

use crate::artifacts_model::ReceivedFile;

/// The files with the names they have inside the artifact: without the folders that all of them are in.
pub(crate) fn names(files: &[ReceivedFile]) -> Vec<&str> {
    let folder = |path: &str| path.rsplit_once('/').map_or(0, |(folder, _)| folder.len() + 1);
    let mut shared = files.first().map_or("", |file| &file.path);
    shared = shared.get(..folder(shared)).unwrap_or_default();
    for file in files {
        while !file.path.starts_with(shared) {
            let above = shared.strip_suffix('/').unwrap_or(shared);
            shared = above.get(..folder(above)).unwrap_or_default();
        }
    }
    files.iter().map(|file| file.path.strip_prefix(shared).unwrap_or(&file.path)).collect()
}

/// The content decides what is a picture, and the name about everything else.
pub(crate) fn pack(name: &str, file: &StoredFile) -> PackedFile {
    let by_name = media_type(name);
    let only_named_so = matches!(by_name, "image/png" | "image/jpeg" | "image/gif" | "image/webp");
    let by_name = if only_named_so { "application/octet-stream" } else { by_name };
    PackedFile {
        path: name.into(),
        media_type: file.media_type.as_deref().unwrap_or(by_name).into(),
        size: file.size,
        sha256: file.hash.to_string(),
    }
}

/// Two names that only differ in capital letters would be one file on many computers.
pub(crate) fn same_name<'a>(names: &[&'a str]) -> Option<&'a str> {
    let mut known = BTreeSet::new();
    names.iter().copied().find(|name| !known.insert(name.to_lowercase()))
}

#[cfg(test)]
mod tests {
    use huxflux_kernel::FileHash;

    use super::*;

    fn received(paths: &[&str]) -> Vec<ReceivedFile> {
        let file = |path: &&str| ReceivedFile { path: (*path).into(), hash: FileHash::of(b"") };
        paths.iter().map(file).collect()
    }

    #[test]
    fn names_leave_out_the_folders_that_all_are_in() {
        for (paths, expected) in [
            (vec!["docs/report.md"], vec!["report.md"]),
            (vec!["out/dist/index.html", "out/dist/a/b.js"], vec!["index.html", "a/b.js"]),
            (vec!["out/a/b.js", "out/index.html"], vec!["a/b.js", "index.html"]),
            (vec!["docs/a.md", "img/a.png"], vec!["docs/a.md", "img/a.png"]),
            (vec!["dist/a.js", "dist2/b.js"], vec!["dist/a.js", "dist2/b.js"]),
            (vec!["é/a", "é/b"], vec!["a", "b"]),
            (vec![], vec![]),
        ] {
            assert_eq!(names(&received(&paths)), expected);
        }
    }

    #[test]
    fn a_file_is_only_a_picture_if_its_content_is_one() {
        let packed = |name: &str, media_type: Option<&str>| {
            let hash = FileHash::of(b"");
            pack(name, &StoredFile { hash, size: 1, media_type: media_type.map(Into::into), pixels: None })
                .media_type
        };
        assert_eq!(packed("a.png", None), "application/octet-stream");
        assert_eq!(packed("a.png", Some("image/jpeg")), "image/jpeg");
        assert_eq!(packed("a.html", Some("image/png")), "image/png");
        assert_eq!(packed("a.svg", None), "image/svg+xml");
        assert_eq!(packed("a.html", None), "text/html");
    }

    #[test]
    fn names_must_differ_in_more_than_capitals() {
        assert_eq!(same_name(&["a", "b/A", "B/a"]), Some("B/a"));
        assert_eq!(same_name(&["a", "b"]), None);
    }
}
