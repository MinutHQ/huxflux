//! Takes out what nobody else should read, before something is saved or shown. Pure.

use std::path::Path;

use regex::{Captures, Regex};

const REMOVED: &str = "[removed]";
/// Of a line, in bytes.
const MOST: usize = 500;
/// What is looked at of a longer line. Far more than what is kept of it.
const LOOKED_AT: usize = 16 * 1024;
/// Shorter ones would also be found in ordinary words.
const SHORTEST_SECRET: usize = 6;
/// Names of users that are also ordinary words.
const ORDINARY: [&str; 8] = ["root", "admin", "user", "runner", "huxflux", "hub", "home", "main"];

/// Each with what it is replaced by. The order matters.
const PATTERNS: [(&str, &str); 9] = [
    (r"(?i)(?:/Users|/home)/[^/\s:;,]+", "~"),
    (r"(?i)\b[a-z]:\\Users\\[^\\\s:;,]+", "~"),
    // The name and password in an address, and everything after its path.
    (r#"([a-zA-Z][a-zA-Z0-9+.-]*://)[^\s/"'<>]*@"#, "${1}[removed]@"),
    (r#"([a-zA-Z][a-zA-Z0-9+.-]*://[^\s?#"'<>]*)[?#][^\s"'<>]*"#, "${1}?[removed]"),
    (
        r#"(?i)([\w-]*(?:password|passwd|passphrase|pwd|cookie|authorization)[\w-]*["']?\s*[:=]\s*)\S.*"#,
        "${1}[removed]",
    ),
    (r"(?i)\b(bearer|basic|digest)\s+[a-z0-9._~+/=-]{6,}", "${1} [removed]"),
    (
        r#"(?i)([\w-]*(?:secret|token|credential|api[_-]?key|private[_-]?key|access[_-]?key)[\w-]*["']?\s*[:=]\s*)(?:"[^"]*"|'[^']*'|[^\s,;&})]+)"#,
        "${1}[removed]",
    ),
    (
        r"\b(?:sk-|sk_|pk_|rk_|gh[opsur]_|glpat-|xox[a-z]-|AKIA|AIza|whsec_|npm_|hf_|eyJ|huxflux_)[A-Za-z0-9_.-]{6,}",
        REMOVED,
    ),
    (r"[\w.+-]+@[\w-]+\.[\w.-]*\w", "[address]"),
];

/// Everything that is made by chance, such as keys that no pattern knows.
const LONG_WORD: &str = r"[A-Za-z0-9_+/=-]{20,}";

pub struct Hide {
    /// The longest first, because one can be a part of another.
    known: Vec<String>,
    home: Option<String>,
    user: Option<Regex>,
    patterns: Vec<(Regex, &'static str)>,
    long_word: Option<Regex>,
}

impl Hide {
    /// `home` is the user's own home folder. `secrets` are those that this process knows.
    pub fn new(home: Option<&Path>, secrets: &[String]) -> Self {
        // Each line of a key by itself, because a log has one line at a time.
        let lines = secrets.iter().flat_map(|secret| secret.lines()).map(str::trim);
        let mut known: Vec<String> =
            lines.filter(|line| line.len() >= SHORTEST_SECRET).map(ToOwned::to_owned).collect();
        known.sort_by_key(|secret| std::cmp::Reverse(secret.len()));
        known.dedup();
        let user = home.and_then(|home| home.file_name()?.to_str());
        let user = user.filter(|user| user.len() > 2 && !ORDINARY.contains(user));
        let user = user.and_then(|user| Regex::new(&format!(r"(?i)\b{}\b", regex::escape(user))).ok());
        // A test makes sure that all of them are right.
        let patterns = PATTERNS.iter().filter_map(|(find, put)| Some((Regex::new(find).ok()?, *put)));
        Self {
            known,
            home: home.and_then(|home| home.to_str()).filter(|home| home.len() > 1).map(ToOwned::to_owned),
            user,
            patterns: patterns.collect(),
            long_word: Regex::new(LONG_WORD).ok(),
        }
    }

    pub fn lines<T: AsRef<str>>(&self, lines: impl IntoIterator<Item = T>) -> Vec<String> {
        let mut is_key = false;
        let mut left = Vec::new();
        for line in lines {
            let line = line.as_ref();
            let begins = line.contains("-----BEGIN ") && line.contains("KEY");
            if begins && !is_key {
                left.push(REMOVED.to_owned());
            }
            is_key = (is_key || begins) && !line.contains("-----END ");
            if !is_key && !begins && !line.contains("-----END ") {
                left.push(self.line(line));
            }
        }
        left
    }

    pub fn line(&self, line: &str) -> String {
        let mut text = without_controls(clip(line, LOOKED_AT));
        for secret in &self.known {
            if text.contains(secret.as_str()) {
                text = text.replace(secret.as_str(), REMOVED);
            }
        }
        if let Some(home) = &self.home {
            text = text.replace(home.as_str(), "~");
        }
        for (pattern, put) in &self.patterns {
            text = pattern.replace_all(&text, *put).into_owned();
        }
        if let Some(long_word) = &self.long_word {
            let keep = |found: &Captures<'_>| {
                let word = found.get(0).map_or("", |word| word.as_str());
                if is_by_chance(word) { REMOVED.into() } else { word.to_owned() }
            };
            text = long_word.replace_all(&text, keep).into_owned();
        }
        if let Some(user) = &self.user {
            text = user.replace_all(&text, "[user]").into_owned();
        }
        if text.len() > MOST {
            text = format!("{}…", clip(&text, MOST));
        }
        text
    }
}

fn clip(text: &str, bytes: usize) -> &str {
    text.get(..text.floor_char_boundary(bytes)).unwrap_or(text)
}

/// Colours and the like, which could also hide something in a terminal.
fn without_controls(text: &str) -> String {
    let (mut left, mut letters) = (String::with_capacity(text.len()), text.chars().peekable());
    while let Some(letter) = letters.next() {
        if letter == '\u{1b}' && letters.next_if_eq(&'[').is_some() {
            letters.by_ref().find(|letter| ('@'..='~').contains(letter));
        } else if letter == '\t' {
            left.push(' ');
        } else if !letter.is_control() {
            left.push(letter);
        }
    }
    left
}

/// Words and paths have their digits in few places. Our own IDs are kept, because they open nothing.
fn is_by_chance(word: &str) -> bool {
    let is_own_id = word.split_once('_').is_some_and(|(kind, rest)| {
        kind.len() == 3 && rest.len() == 32 && rest.bytes().all(|byte| byte.is_ascii_hexdigit())
    });
    let is_path = word.contains('/') && !word.bytes().any(|byte| byte.is_ascii_uppercase());
    let pairs = word.bytes().zip(word.bytes().skip(1));
    let changes = pairs.filter(|(one, next)| {
        (one.is_ascii_digit() && next.is_ascii_alphabetic())
            || (one.is_ascii_alphabetic() && next.is_ascii_digit())
    });
    !is_own_id && !is_path && changes.count() >= 2
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hide(secrets: &[&str]) -> Hide {
        let secrets: Vec<_> = secrets.iter().map(|secret| (*secret).to_owned()).collect();
        Hide::new(Some(Path::new("/Users/annalena")), &secrets)
    }

    #[test]
    fn every_pattern_is_right() {
        let hide = hide(&[]);
        assert_eq!(hide.patterns.len(), PATTERNS.len());
        assert!(hide.long_word.is_some());
    }

    #[test]
    fn a_known_secret_is_gone_wherever_it_is() {
        let hide = hide(&["plain words", "plain words and more", "", "abc", "first line\nsecond line"]);
        for (line, expected) in [
            ("x plain words and more y", "x [removed] y"),
            ("xplain wordsy", "x[removed]y"),
            ("abc stays, because it is too short", "abc stays, because it is too short"),
            ("the second line alone", "the [removed] alone"),
        ] {
            assert_eq!(hide.line(line), expected);
        }
    }

    #[test]
    fn what_looks_like_a_secret_is_gone() {
        let hide = hide(&[]);
        let hex = "0123456789abcdef".repeat(4);
        for (line, secret) in [
            ("url https://anna:s3cret@mail.example.com/x", "s3cret"),
            ("postgres://me:p%40ss@host/db", "p%40ss"),
            ("huxflux://pair?code=ABC", "ABC"),
            ("https://a.dev/cb?code=short&x=1 done", "short"),
            ("https://a.dev/x#frag", "frag"),
            ("Authorization: Basic YTpi", "YTpi"),
            ("sent bearer abcdef.ghi", "abcdef"),
            ("password = correct horse battery", "horse"),
            (r#"{"password": "a b"}"#, "a b"),
            ("DB_PASSWORD=hunter", "hunter"),
            ("set-cookie: a=bcd; e=fgh", "fgh"),
            ("api_key: 'tiny', next", "tiny"),
            ("client_secret=tiny", "tiny"),
            ("x-access-token=tiny", "tiny"),
            ("key sk-abcdefgh", "abcdefgh"),
            ("ghp_abcdefghij", "abcdefghij"),
            ("whsec_MfKQ9r8GKYqr", "MfKQ9r8"),
            (&format!("huxflux_user_{hex}"), "abcdef"),
            (&format!("plain {hex}"), "abcdef"),
            ("zJ4kQ9xW2mN7pR5tV8yB3cF6 alone", "zJ4kQ9"),
            ("MIIB/Ka8+Zx9Qq/1Ty7Uu/Pp0Ll=", "Zx9Qq"),
            ("anna.b@example.com wrote", "anna.b"),
        ] {
            let left = hide.line(line);
            assert!(!left.contains(secret), "{left}");
            assert!(left.contains("[removed]") || left.contains("[address]"), "{left}");
        }
    }

    #[test]
    fn nobody_sees_the_name_of_the_user() {
        let hide = hide(&[]);
        for (line, expected) in [
            ("read /Users/annalena/.huxflux/hub.db", "read ~/.huxflux/hub.db"),
            ("read /home/annalena: no", "read ~: no"),
            ("read /home/somebody/x", "read ~/x"),
            (r"read C:\Users\Anna\x", r"read ~\x"),
            ("hello AnnaLena.", "hello [user]."),
            ("annalenas", "annalenas"),
        ] {
            assert_eq!(hide.line(line), expected);
        }
        assert_eq!(Hide::new(Some(Path::new("/root")), &[]).line("the root of /root/x"), "the root of ~/x");
    }

    #[test]
    fn what_helps_to_find_a_mistake_stays() {
        let hide = hide(&[]);
        for line in [
            "2026-01-01T12:00:00.123456Z ERROR huxflux_hub::hub_process: the hub ended: code 101",
            "panicked at crates/store/src/writer.rs:120:9",
            "/rustc/library/std/src/sys/pal/unix/thread.rs:107",
            "built for x86_64-unknown-linux-gnu",
            "agent agt_0199f0aa11bb22cc33dd44ee55ff6677 stopped",
            "http://127.0.0.1:4380 answers",
            "a tokenizer is no secret",
        ] {
            assert_eq!(hide.line(line), line);
        }
    }

    #[test]
    fn a_key_over_many_lines_is_gone_as_a_whole() {
        let text = "a\n-----BEGIN PRIVATE KEY-----\nabc\ndef\n-----END PRIVATE KEY-----\nb";
        assert_eq!(hide(&[]).lines(text.lines()), ["a", "[removed]", "b"]);
        let cut = "a\n-----BEGIN EC PRIVATE KEY-----\nabc";
        assert_eq!(hide(&[]).lines(cut.lines()), ["a", "[removed]"]);
    }

    #[test]
    fn long_lines_are_cut_after_hiding_and_colours_are_gone() {
        let secret = "planted secret";
        let line = format!("{}{secret}", "é ".repeat(MOST / 3 - 3));
        let left = hide(&[secret]).line(&line);
        assert!(!left.contains("plant") && left.len() <= MOST + 3, "{left}");
        assert_eq!(hide(&[]).line("\u{1b}[31mred\u{1b}[0m\u{7} x\ty"), "red x y");
    }
}
