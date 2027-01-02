//! Stands in for the Mac's `security` program, for a harness with limits that looks for its own login with it. The
//! runner decides which entry that is, and does the rest.

use std::{
    io::{self, Read},
    path::Path,
};

use serde::{Deserialize, Serialize};

use crate::{FAILED, Terminal, hux_runner::exchange};

/// Set by the runner. Holds the path of the socket that belongs to this harness's program.
pub const KEYCHAIN_SOCKET: &str = "HUXFLUX_KEYCHAIN";

/// What `security` says with its exit code.
pub const NO_SUCH_ENTRY: u8 = 44;
/// It may work later. So it also stands for a runner that can't be reached.
pub const LOCKED: u8 = 36;

/// As much as `security` itself reads from one line.
const LONGEST: u64 = 4096;

/// One line of JSON. Nothing else can be asked for: no list, no deletion and no other Keychain.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum KeychainAsked {
    Read {
        name: String,
    },
    /// The value as hexadecimal digits.
    Replace {
        name: String,
        value: String,
    },
}

/// One line of JSON.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeychainAnswer {
    Value(String),
    Replaced,
    /// The exit code, and why.
    Refused(u8, String),
}

pub fn is_for_keychain(program: &str) -> bool {
    Path::new(program).file_name().is_some_and(|name| name == "security")
}

/// Returns the exit code.
pub fn run_for_keychain(
    arguments: &[String],
    socket: Option<&Path>,
    terminal: &mut Terminal<'_>,
) -> io::Result<u8> {
    let (code, why) = match answer(arguments, socket, terminal.input) {
        Ok(KeychainAnswer::Value(value)) => {
            writeln!(terminal.output, "{value}")?;
            return Ok(0);
        }
        Ok(KeychainAnswer::Replaced) => return Ok(0),
        Ok(KeychainAnswer::Refused(code, why)) => (code, why),
        Err((code, why)) => (code, why.to_owned()),
    };
    writeln!(terminal.problems, "security: {why}")?;
    Ok(code)
}

fn answer(
    arguments: &[String],
    socket: Option<&Path>,
    input: &mut dyn Read,
) -> Result<KeychainAnswer, (u8, &'static str)> {
    let refused = (FAILED, "With limits, only the login of this coding agent can be read and replaced.");
    let asked = if arguments == ["-i"] { from_line(input) } else { asked(arguments) };
    let asked = asked.ok_or(refused)?;
    let gone = (LOCKED, "Huxflux can't be reached now.");
    let line = serde_json::to_string(&asked).map_err(|_| refused)?;
    let answer = exchange(socket.ok_or(gone)?, &format!("{line}\n")).map_err(|_| gone)?;
    serde_json::from_str(&answer).map_err(|_| gone)
}

/// A command on the input, as `security -i` takes it. Only one.
fn from_line(input: &mut dyn Read) -> Option<KeychainAsked> {
    let mut text = String::new();
    input.take(LONGEST + 1).read_to_string(&mut text).ok()?;
    let line = text.strip_suffix('\n').unwrap_or(&text);
    (text.len() as u64 <= LONGEST).then(|| words(line)).flatten().and_then(|words| asked(&words))
}

/// Words with spaces are in quotes. Anything more special isn't understood, so it is refused.
fn words(line: &str) -> Option<Vec<String>> {
    if line.contains(['\\', '\'', '\n', '\r']) {
        return None;
    }
    let mut words = Vec::new();
    for (at, part) in line.split('"').enumerate() {
        if at % 2 == 1 {
            words.push(part.to_owned());
        } else {
            words.extend(part.split_ascii_whitespace().map(ToOwned::to_owned));
        }
    }
    line.matches('"').count().is_multiple_of(2).then_some(words)
}

/// The account isn't passed on, because the runner knows it.
fn asked(words: &[String]) -> Option<KeychainAsked> {
    let (command, mut options) = words.split_first()?;
    let (mut name, mut value, mut account, mut flag) = (None, None, None, None);
    while let Some((option, rest)) = options.split_first() {
        options = rest;
        let place = match (command.as_str(), option.as_str()) {
            ("find-generic-password", "-w") | ("add-generic-password", "-U") => {
                flag.replace(()).is_none().then_some(())?;
                continue;
            }
            (_, "-s") => &mut name,
            (_, "-a") => &mut account,
            ("add-generic-password", "-X" | "-w") => &mut value,
            _ => return None,
        };
        let (given, rest) = options.split_first()?;
        options = rest;
        let given =
            if command == "add-generic-password" && option == "-w" { digits(given) } else { given.clone() };
        place.replace(given).is_none().then_some(())?;
    }
    let (name, ()) = (name?, flag?);
    match (command.as_str(), value) {
        ("find-generic-password", None) => Some(KeychainAsked::Read { name }),
        ("add-generic-password", Some(value)) => Some(KeychainAsked::Replace { name, value }),
        _ => None,
    }
}

fn digits(text: &str) -> String {
    text.bytes().fold(String::new(), |digits, byte| format!("{digits}{byte:02x}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn understood(line: &str) -> Option<String> {
        let asked = from_line(&mut line.as_bytes())?;
        Some(serde_json::to_string(&asked).unwrap())
    }

    #[test]
    fn what_a_harness_asks_is_understood() {
        for (line, expected) in [
            (r#"find-generic-password -a "me" -w -s "Login-1""#, r#"{"read":{"name":"Login-1"}}"#),
            (
                "add-generic-password -U -a \"me\" -s \"A login\" -X \"6162\"\n",
                r#"{"replace":{"name":"A login","value":"6162"}}"#,
            ),
            (
                "add-generic-password -U -a me -s Login -w ab",
                r#"{"replace":{"name":"Login","value":"6162"}}"#,
            ),
        ] {
            assert_eq!(understood(line).as_deref(), Some(expected), "{line}");
        }
    }

    #[test]
    fn everything_else_is_refused() {
        let long = format!("add-generic-password -U -a me -s Login -X {}", "61".repeat(2048));
        for line in [
            "",
            "-i",
            "dump-keychain",
            "list-keychains",
            "delete-generic-password -a me -s Login",
            "find-internet-password -a me -w -s Login",
            // Where the entry is, and not what is in it.
            "find-generic-password -a me -s Login",
            "find-generic-password -a me -w",
            "find-generic-password -g -a me -w -s Login",
            "find-generic-password -a me -w -s Login /other.keychain",
            "find-generic-password -a me -w -s Login -s Other",
            "find-generic-password -a me -w -s",
            "add-generic-password -a me -s Login -X 61",
            "add-generic-password -U -A -a me -s Login -X 61",
            "add-generic-password -U -T /bin/sh -a me -s Login -X 61",
            "add-generic-password -U -a me -s Login -X 61 /other.keychain",
            "add-generic-password -U -a me -s Login -X 61 -w a",
            "find-generic-password -a me -w -s Login\ndump-keychain",
            "find-generic-password -a me -w -s \"Login",
            "find-generic-password -a me -w -s Log\\in",
            &long,
        ] {
            assert_eq!(understood(line), None, "{line}");
        }
    }

    #[test]
    fn it_is_known_by_its_name() {
        assert!(is_for_keychain("/x/keychain/security") && is_for_keychain("security"));
        assert!(!is_for_keychain("/x/security/hux") && !is_for_keychain("hux"));
    }

    #[test]
    fn without_the_runner_the_login_may_come_back_later() {
        let words = ["find-generic-password", "-w", "-s", "Login"].map(ToOwned::to_owned);
        let (mut output, mut problems) = (Vec::new(), Vec::new());
        let mut terminal = Terminal { input: &mut io::empty(), output: &mut output, problems: &mut problems };
        for socket in [None, Some(Path::new("/not/here"))] {
            assert_eq!(run_for_keychain(&words, socket, &mut terminal).unwrap(), LOCKED);
        }
        assert!(output.is_empty() && !problems.is_empty());
    }
}
