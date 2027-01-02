//! Files that a text names, such as `@src/main.rs`. The agent gets their path and reads them if it wants to.

use std::path::{Component, Path};

use huxflux_kernel::Result;
use tokio::task::spawn_blocking;

use crate::runner_browse::inside;

/// Each one is looked up on the disk. A text with more is no message that somebody typed.
const MOST: usize = 1000;
/// What often comes right after a path.
const AFTER: &[char] = &['.', ',', ';', ':', '!', '?', ')', ']', '}', '\'', '"', '*', '`'];

/// Harnesses treat an `@path` differently: some put the whole file into the prompt without asking, also one from
/// outside the workspace, and others don't know it. So none is left that could be opened.
pub(crate) async fn name_files(text: String, top: &Path, is_command: bool) -> Result<String> {
    if !text.contains('@') {
        return Ok(text);
    }
    let top = top.to_owned();
    Ok(spawn_blocking(move || named(&text, &top, is_command)).await?)
}

fn named(text: &str, top: &Path, is_command: bool) -> String {
    let (mut result, mut rest, mut looked_up) = (String::with_capacity(text.len()), text, 0);
    while let Some((before, after)) = rest.split_once('@') {
        result.push_str(before);
        let starts = result.chars().next_back().is_none_or(char::is_whitespace);
        let Some(mention) = Mention::at_start(after).filter(|_| starts) else {
            result.push('@');
            rest = after;
            continue;
        };
        looked_up += 1;
        let place = if looked_up > MOST { mention.guess() } else { mention.look_up(top) };
        let length = match place {
            Place::Here { path, length } => {
                result.push_str(&written(path, is_command));
                length
            }
            Place::Outside => {
                result.push_str("@ ");
                0
            }
            Place::Nowhere => {
                result.push('@');
                0
            }
        };
        rest = after.get(length..).unwrap_or_default();
    }
    result + rest
}

/// A command takes words as they are.
fn written(path: &str, is_command: bool) -> String {
    match (is_command, path.contains('`'), path.contains(char::is_whitespace)) {
        (true, _, false) => path.into(),
        (false, false, _) => format!("`{path}`"),
        _ => format!("\"{path}\""),
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Place<'a> {
    /// In the workspace. `length` is how much of the text it takes.
    Here {
        path: &'a str,
        length: usize,
    },
    Outside,
    /// It is gone, or was never meant as a file, such as the name of a person.
    Nowhere,
}

struct Mention<'a> {
    path: &'a str,
    is_quoted: bool,
}

impl<'a> Mention<'a> {
    /// A path with spaces is in quotation marks.
    fn at_start(after: &'a str) -> Option<Self> {
        if let Some(quoted) = after.strip_prefix('"') {
            let line = quoted.lines().next()?;
            let path = line.split_once('"').map_or(line, |(path, _)| path);
            return (!path.is_empty()).then_some(Self { path, is_quoted: true });
        }
        let path = after.split(char::is_whitespace).next()?;
        (!path.is_empty()).then_some(Self { path, is_quoted: false })
    }

    /// Some harnesses also take lines, such as `src/main.rs#L3`.
    fn look_up(&self, top: &Path) -> Place<'a> {
        let without_lines = self.path.split('#').next().unwrap_or(self.path);
        if self.is_quoted {
            let is_outside = self.at(top, without_lines) == Place::Outside;
            return if is_outside { Place::Outside } else { self.at(top, self.path) };
        }
        let guesses = [self.path, self.path.trim_end_matches(AFTER), without_lines];
        let mut places = guesses.into_iter().map(|path| self.at(top, path));
        places.find(|place| *place != Place::Nowhere).unwrap_or(Place::Nowhere)
    }

    fn at(&self, top: &Path, path: &'a str) -> Place<'a> {
        if path.is_empty() {
            return Place::Nowhere;
        }
        if leads_out(path) {
            return Place::Outside;
        }
        match inside(top, path) {
            Ok(_) => Place::Here { path, length: path.len() + if self.is_quoted { 2 } else { 0 } },
            Err(error) if error.code() == "outside_workspace" => Place::Outside,
            Err(_) => Place::Nowhere,
        }
    }

    fn guess(&self) -> Place<'a> {
        if leads_out(self.path) { Place::Outside } else { Place::Nowhere }
    }
}

/// Also one for another kind of computer, because a harness may understand it.
fn leads_out(path: &str) -> bool {
    path.starts_with(['/', '\\', '~'])
        || path.get(1..2) == Some(":")
        || path.split(['/', '\\']).any(|part| [".", ".."].contains(&part))
        || Path::new(path).components().any(|part| matches!(part, Component::RootDir | Component::Prefix(_)))
}

#[cfg(test)]
mod tests {
    #![expect(clippy::disallowed_methods, reason = "tests can wait for the disk")]

    use super::*;

    fn folder() -> tempfile::TempDir {
        let folder = tempfile::tempdir().unwrap();
        let (top, outside) = (folder.path().join("work"), folder.path().join("secret"));
        std::fs::create_dir_all(top.join("src/my app")).unwrap();
        for file in ["src/main.rs", "src/my app/a.rs", "tick`s", ".env", "a.b"] {
            std::fs::write(top.join(file), "content").unwrap();
        }
        std::fs::write(&outside, "secret").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, top.join("link")).unwrap();
        folder
    }

    #[test]
    fn a_file_is_named_by_its_path() {
        let folder = folder();
        let top = folder.path().join("work");
        for (text, message, command) in [
            ("@src/main.rs", "`src/main.rs`", "src/main.rs"),
            ("see @src/main.rs, please", "see `src/main.rs`, please", "see src/main.rs, please"),
            ("in @src/ or\n@src.", "in `src/` or\n`src`.", "in src/ or\nsrc."),
            ("@\"src/my app/a.rs\"!", "`src/my app/a.rs`!", "\"src/my app/a.rs\"!"),
            ("@tick`s", "\"tick`s\"", "tick`s"),
            ("@src/main.rs#L3", "`src/main.rs`#L3", "src/main.rs#L3"),
            ("@a.b @a.b.", "`a.b` `a.b`.", "a.b a.b."),
        ] {
            assert_eq!(named(text, &top, false), message);
            assert_eq!(named(text, &top, true), command);
        }
    }

    #[test]
    fn what_is_no_file_here_stays_as_it_was() {
        let folder = folder();
        for text in [
            "@gone.rs",
            "@someone thanks",
            "me@src/main.rs",
            "(@src)",
            "@types/node",
            "@",
            "a @ b",
            "@\"",
            "@\"gone file\"",
            "@@src",
            "import x from \"@/x\"",
            "ä@é @é",
        ] {
            assert_eq!(named(text, &folder.path().join("work"), false), text);
        }
    }

    #[test]
    fn nothing_outside_can_be_opened_with_it() {
        let folder = folder();
        let top = folder.path().join("work");
        let whole = top.join("src/main.rs").display().to_string();
        for path in [
            "/etc/passwd",
            "~/.ssh/id",
            "../secret",
            "src/../../secret",
            "C:\\x",
            "..\\x",
            "link",
            "link.",
            "link#L1",
            "./link",
            &whole,
        ] {
            assert_eq!(named(&format!("read @{path} now"), &top, false), format!("read @ {path} now"));
        }
        assert_eq!(named("@\"/a b\"", &top, false), "@ \"/a b\"");
        assert_eq!(named("@\"link#1\"", &top, false), "@ \"link#1\"");
        assert_eq!(named("@\"/a b", &top, false), "@ \"/a b", "some don't wait for the end");
        assert_eq!(named("\u{a0}@/etc", &top, false), "\u{a0}@ /etc");
        let many = named(&"@/x ".repeat(MOST + 9), &top, false);
        assert_eq!(many, "@ /x ".repeat(MOST + 9));
    }
}
