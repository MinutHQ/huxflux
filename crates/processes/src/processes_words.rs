//! What to call a program, without what looks like a secret in its command.

/// What a user sees of a program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Described {
    /// Short, such as `npm run dev` or `vite`.
    pub name: String,
    /// All of it, except for what looks like a secret.
    pub command: String,
    pub started_at_ms: i64,
}

const HIDDEN: &str = "•••";
const LONGEST_COMMAND: usize = 1000;
const LONGEST_NAME: usize = 60;
const SHELLS: [&str; 6] = ["sh", "bash", "zsh", "dash", "fish", "ksh"];
const INTERPRETERS: [&str; 9] = ["node", "python", "python3", "ruby", "perl", "deno", "bun", "php", "env"];

/// Names of settings that hold something secret, as parts of a longer name.
const SECRET_PARTS: [&str; 17] = [
    "password",
    "passwd",
    "passphrase",
    "pass",
    "pwd",
    "secret",
    "secrets",
    "token",
    "tokens",
    "key",
    "auth",
    "authorization",
    "credential",
    "credentials",
    "pat",
    "jwt",
    "cookie",
];
const SECRET_ENDS: [&str; 6] = ["password", "secret", "token", "apikey", "accesskey", "privatekey"];
const SECRET_STARTS: [&str; 13] =
    ["sk-", "sk_", "pk_", "rk_", "ghp_", "gho_", "ghs_", "ghu_", "glpat-", "xox", "AKIA", "eyJ", "AIza"];
/// These take a password without a name for it.
const ATTACHED: [(&str, &str); 5] =
    [("mysql", "-p"), ("mysqldump", "-p"), ("mariadb", "-p"), ("sshpass", "-p"), ("redis-cli", "-a")];

pub(crate) fn described(words: &[String], started_at_ms: i64) -> Described {
    let clean = cleaned(words);
    let command = clean.iter().map(|word| quoted(word)).collect::<Vec<_>>().join(" ");
    Described {
        name: cut(&name(&clean), LONGEST_NAME),
        command: cut(&command, LONGEST_COMMAND),
        started_at_ms,
    }
}

/// Whether it only runs a command that it was given.
pub(crate) fn is_only_a_shell(words: &[String]) -> bool {
    script(words).is_some()
}

fn script(words: &[String]) -> Option<&String> {
    let (program, rest) = words.split_first()?;
    if !SHELLS.contains(&base(program)) {
        return None;
    }
    let at = rest.iter().position(|word| word.starts_with('-') && word.ends_with('c'))?;
    rest.iter().skip(at + 1).find(|word| !word.starts_with('-'))
}

fn base(program: &str) -> &str {
    program.trim_start_matches('-').rsplit('/').next().unwrap_or(program)
}

fn name(words: &[String]) -> String {
    if let Some(script) = script(words) {
        let inner: Vec<String> = script.split_whitespace().map(ToOwned::to_owned).collect();
        return if script_is_plain(script) { name(&inner) } else { script.clone() };
    }
    let Some((program, mut rest)) = words.split_first() else { return String::new() };
    // A program that says itself what it does.
    if rest.is_empty() && program.contains(' ') {
        return program.clone();
    }
    let mut called = base(program);
    // On a Mac, that of Python has a capital.
    if INTERPRETERS.contains(&called.to_ascii_lowercase().as_str()) {
        let mut waiting = rest;
        while let Some((word, more)) = waiting.split_first() {
            if word == "-m" || !word.starts_with('-') {
                let what = if word == "-m" { more.first() } else { Some(word) };
                if let Some(what) = what.filter(|what| !what.contains(HIDDEN)) {
                    called = base(what);
                    rest = if word == "-m" { more.get(1..).unwrap_or_default() } else { more };
                }
                break;
            }
            waiting = more;
        }
    }
    let says_something = |word: &&String| {
        word.len() <= 30
            && word.chars().all(|c| c.is_ascii_alphanumeric() || ":_.-".contains(c))
            && !word.starts_with('-')
    };
    let more = rest.iter().take_while(says_something).take(2).map(String::as_str);
    [called].into_iter().chain(more).collect::<Vec<_>>().join(" ")
}

fn script_is_plain(script: &str) -> bool {
    !script.trim().is_empty() && !script.contains(['&', '|', ';', '\n', '(', '<', '>', '$', '`', '"', '\''])
}

fn quoted(word: &str) -> String {
    if word.is_empty() || word.contains(char::is_whitespace) { format!("'{word}'") } else { word.to_owned() }
}

fn cut(text: &str, most: usize) -> String {
    let one_line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if one_line.chars().count() <= most {
        return one_line;
    }
    one_line.chars().take(most.saturating_sub(1)).chain(['…']).collect()
}

fn cleaned(words: &[String]) -> Vec<String> {
    let attached = words.first().and_then(|program| ATTACHED.iter().find(|(name, _)| *name == base(program)));
    let mut cleaner = Cleaner::default();
    let clean = |word: &String| {
        if let Some((_, flag)) = attached {
            if word == flag {
                cleaner.hide_next = true;
                return word.clone();
            }
            if word.starts_with(flag) {
                return format!("{flag}{HIDDEN}");
            }
        }
        cleaner.word(word)
    };
    words.iter().map(clean).collect()
}

#[derive(Default)]
struct Cleaner {
    /// The one before was the name of something secret.
    hide_next: bool,
    /// The one before says who signs in, and this one can have a password after a colon.
    user_next: bool,
}

impl Cleaner {
    /// A word can be a whole script or a header.
    fn word(&mut self, word: &str) -> String {
        if !word.contains(char::is_whitespace) {
            return self.part(word);
        }
        if std::mem::take(&mut self.hide_next) {
            return HIDDEN.into();
        }
        let parts: Vec<_> = word.split_whitespace().map(|part| self.part(part)).collect();
        self.hide_next = false;
        parts.join(" ")
    }

    fn part(&mut self, part: &str) -> String {
        let bare = part.trim_matches(['"', '\'']);
        let says_how = ["bearer", "basic"].contains(&bare.to_lowercase().as_str());
        if std::mem::take(&mut self.user_next)
            && let Some((user, _)) = part.split_once(':')
        {
            return format!("{user}:{HIDDEN}");
        }
        if std::mem::take(&mut self.hide_next) && !bare.starts_with('-') {
            // `Authorization: Bearer …` has a word in between.
            self.hide_next = says_how;
            return if says_how { part.into() } else { HIDDEN.into() };
        }
        if says_how {
            self.hide_next = true;
            return part.into();
        }
        if let Some(name) = bare.strip_suffix(':').or(bare.starts_with('-').then_some(bare))
            && !name.contains('=')
        {
            self.hide_next = is_secret_name(name);
            self.user_next = name == "-u" || name == "--user";
            return part.into();
        }
        if let Some(clean) = address(part) {
            return clean;
        }
        if let Some((name, value)) = part.split_once('=').or_else(|| part.split_once(':'))
            && !value.is_empty()
            && (is_secret_name(name) || looks_secret(value))
        {
            let sign = part.get(name.len()..=name.len()).unwrap_or("=");
            return format!("{name}{sign}{HIDDEN}");
        }
        if looks_secret(part) { HIDDEN.into() } else { part.into() }
    }
}

/// An address, without a password or key in it. `None` if it isn't one.
fn address(part: &str) -> Option<String> {
    let (scheme, rest) = part.split_once("://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let (place, path) = rest.split_at_checked(end)?;
    let place = place.rsplit_once('@').map_or_else(|| place.into(), |(_, host)| format!("{HIDDEN}@{host}"));
    let (path, query) = path.split_once('?').map_or((path, None), |(path, query)| (path, Some(query)));
    let segments: Vec<_> =
        path.split('/').map(|segment| if looks_secret(segment) { HIDDEN } else { segment }).collect();
    let mut clean = format!("{scheme}://{place}{}", segments.join("/"));
    if let Some(query) = query {
        let field = |field: &str| match field.split_once('=') {
            Some((name, value)) if is_secret_name(name) || looks_secret(value) => format!("{name}={HIDDEN}"),
            _ => field.to_owned(),
        };
        clean = format!("{clean}?{}", query.split('&').map(field).collect::<Vec<_>>().join("&"));
    }
    Some(clean)
}

fn is_secret_name(name: &str) -> bool {
    let mut spread = String::new();
    let mut was_small = false;
    for c in name.chars() {
        if c.is_ascii_uppercase() && was_small {
            spread.push(' ');
        }
        was_small = c.is_ascii_lowercase();
        spread.push(if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { ' ' });
    }
    spread
        .split_whitespace()
        .any(|part| SECRET_PARTS.contains(&part) || SECRET_ENDS.iter().any(|end| part.ends_with(end)))
}

fn looks_secret(value: &str) -> bool {
    let value = value.trim_matches(['"', '\'']);
    if SECRET_STARTS.iter().any(|start| value.len() > start.len() + 8 && value.starts_with(start)) {
        return true;
    }
    let has = |kind: fn(&char) -> bool| value.chars().any(|c| kind(&c));
    let is_one_piece = value.chars().all(|c| c.is_ascii_alphanumeric() || "+_-=~".contains(c));
    let is_mixed =
        has(char::is_ascii_digit) && has(char::is_ascii_lowercase) && has(char::is_ascii_uppercase);
    let is_number = value.len() >= 32 && value.chars().all(|c| c.is_ascii_hexdigit());
    is_one_piece && (value.len() >= 20 && is_mixed || is_number)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(words: &[&str]) -> Described {
        described(&words.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>(), 0)
    }

    #[test]
    fn a_program_has_the_name_that_people_use() {
        for (words, expected) in [
            (&["python3", "-u", "a.py"][..], "a.py"),
            (&["npm run dev"], "npm run dev"),
            (&["node", "/w/node_modules/.bin/vite", "--port", "3000"], "vite"),
            (&["/usr/bin/python3", "-u", "-m", "http.server", "8000"], "http.server 8000"),
            (&["python3", "app/main.py"], "main.py"),
            (&["/Python.app/Contents/MacOS/Python", "-m", "http.server", "80"], "http.server 80"),
            (&["/bin/sh", "-c", "cargo run --release"], "cargo run"),
            (&["bash", "-lc", "make dev"], "make dev"),
            (&["/usr/bin/env", "node", "server.js"], "node server.js"),
            (&["-bash"], "bash"),
            (&["sleep", "300"], "sleep 300"),
            (&["postgres: writer process   "], "postgres: writer process"),
            (&["node", "-e", "x"], "x"),
            (&[], ""),
        ] {
            assert_eq!(told(words).name, expected, "{words:?}");
        }
        assert_eq!(told(&["x".repeat(99).as_str()]).name.chars().count(), LONGEST_NAME);
    }

    #[test]
    fn what_looks_like_a_secret_is_hidden_everywhere() {
        let key = "sEcReT0123456789abcdefXY";
        for words in [
            &["app", "--token", key][..],
            &["app", "--api-key=hunter2-sEcReT0"],
            &["app", "--apiKey", "sEcReT0"],
            &["env", "DB_PASSWORD=sEcReT0", "app"],
            &["sh", "-c", "GITHUB_TOKEN=sEcReT0 npm start"],
            &["sh", "-c", "app --password sEcReT0 && other"],
            &["curl", "-H", "Authorization: Bearer sEcReT0", "http://x"],
            &["curl", "-H", "x-api-key: sEcReT0"],
            &["curl", "-u", "me:sEcReT0"],
            &["psql", "postgres://me:sEcReT0@db:5432/app"],
            &["curl", "https://x.dev/a?token=sEcReT0&b=1"],
            &["curl", "https://x.dev/hooks/sEcReT0123456789abcdefXY"],
            &["mysql", "-psEcReT0"],
            &["sshpass", "-p", "sEcReT0", "ssh", "x"],
            &["app", key],
            &["app", "--x", "ghp_sEcReT0aaaaaaaaaa"],
            &[&format!("title with {key}")],
        ] {
            let Described { name, command, .. } = told(words);
            assert!(
                !command.contains("sEcReT0") && !name.contains("sEcReT0"),
                "{words:?}: {name} | {command}"
            );
            assert!(command.contains(HIDDEN), "{command}");
        }
    }

    #[test]
    fn ordinary_words_stay() {
        for words in [
            &["vite", "--port", "3000", "--host", "0.0.0.0"][..],
            &["cargo", "test", "-p", "huxflux-runner", "--test", "all"],
            &["node", "/home/me/My-App-2024/node_modules/.bin/next-router-worker.js"],
            &["app", "--author", "me", "--keyboard=us", "http://localhost:3000/a?page=2"],
            &["tail", "-f", "a.log"],
        ] {
            assert_eq!(told(words).command, words.join(" "));
        }
    }

    #[test]
    fn a_long_command_is_cut() {
        let command = told(&["echo", &"word ".repeat(1000)]).command;
        assert_eq!(command.chars().count(), LONGEST_COMMAND);
    }

    #[test]
    fn only_a_shell_with_a_command_steps_aside() {
        let is =
            |words: &[&str]| is_only_a_shell(&words.iter().map(|word| (*word).into()).collect::<Vec<_>>());
        assert!(
            is(&["/bin/bash", "-c", "npm run dev"])
                && is(&["bash", "-lc", "x"])
                && is(&["bash", "-c", "-l", "x"])
        );
        assert!(
            !is(&["bash"]) && !is(&["bash", "build.sh"]) && !is(&["node", "-c", "x"]) && !is(&["bash", "-c"])
        );
    }
}
