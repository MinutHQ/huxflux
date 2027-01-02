/// `None` if it isn't text.
pub fn count_lines(content: &[u8]) -> Option<u64> {
    if content.iter().take(8000).any(|byte| *byte == 0) {
        return None;
    }
    if content.is_empty() {
        return Some(0);
    }
    let lines = content.strip_suffix(b"\n").unwrap_or(content).split(|byte| *byte == b'\n').count();
    u64::try_from(lines).ok()
}

/// Is `path` one of these files, or inside one of these folders?
pub fn is_within(path: &str, places: &[String]) -> bool {
    places.iter().any(|place| {
        path.strip_prefix(place.trim_end_matches('/'))
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_are_counted_like_an_editor_shows_them() {
        for (content, lines) in [("", 0), ("a", 1), ("a\n", 1), ("a\nb", 2), ("\n\n", 2)] {
            assert_eq!(count_lines(content.as_bytes()), Some(lines), "{content:?}");
        }
        assert_eq!(count_lines(b"PNG\0\n"), None);
    }

    #[test]
    fn a_folder_contains_only_what_is_in_it() {
        let places = ["src/".to_owned(), "a.txt".to_owned()];
        for (path, expected) in
            [("src/x", true), ("src", true), ("src2/x", false), ("a.txt", true), ("a.txt2", false)]
        {
            assert_eq!(is_within(path, &places), expected, "{path}");
        }
    }
}
