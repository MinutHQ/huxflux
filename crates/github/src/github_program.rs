use std::{ffi::OsString, io, process::Stdio};

use huxflux_pulls::{HostError, HostErrorKind};
use tokio::{io::AsyncWriteExt, process::Command};

use crate::github_connection::{Ask, Connection, Reply};

/// These would send requests elsewhere, or print what they contain.
const NOT_INHERITED: [&str; 4] = ["GH_HOST", "GH_REPO", "GH_DEBUG", "DEBUG"];
/// What the program ends with if nobody has signed in.
const NOT_SIGNED_IN: i32 = 4;

/// Sends requests through GitHub's own program, `gh`, which adds the user's sign-in itself.
/// So Huxflux never sees the token.
pub struct Program {
    program: OsString,
    domain: String,
}

impl Program {
    pub fn new(domain: &str) -> Self {
        Self::at("gh", domain)
    }

    pub fn at(program: impl Into<OsString>, domain: &str) -> Self {
        Self { program: program.into(), domain: domain.into() }
    }

    fn command(&self, ask: &Ask) -> Command {
        let mut command = Command::new(&self.program);
        command.args(["api", "--include", "--hostname", &self.domain]);
        command.args(["--header", "Accept: application/vnd.github+json"]);
        command.args(["--header", "X-GitHub-Api-Version: 2022-11-28"]);
        if let Some(known) = &ask.known {
            command.args(["--header", &format!("If-None-Match: {known}")]);
        }
        if ask.body.is_some() {
            command.args(["--method", ask.method.as_str(), "--input", "-"]);
        }
        command.arg(&ask.path);
        for name in NOT_INHERITED {
            command.env_remove(name);
        }
        command
            .env("GH_PROMPT_DISABLED", "1")
            .env("GH_NO_UPDATE_NOTIFIER", "1")
            .env("NO_COLOR", "1")
            .stdin(if ask.body.is_some() { Stdio::piped() } else { Stdio::null() })
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        command
    }
}

#[async_trait::async_trait]
impl Connection for Program {
    async fn send(&self, ask: Ask) -> Result<Reply, HostError> {
        let failed = |error: io::Error| match error.kind() {
            io::ErrorKind::NotFound => {
                let message =
                    "Install GitHub's program `gh` where the hub runs, and sign in with `gh auth login`.";
                HostError { kind: HostErrorKind::NotSignedIn, message: message.into() }
            }
            _ => unavailable(&format!("`gh` could not be used: {error}.")),
        };
        let mut child = self.command(&ask).spawn().map_err(failed)?;
        if let (Some(body), Some(mut input)) = (&ask.body, child.stdin.take()) {
            // If it doesn't read this, its answer says why.
            input.write_all(body.to_string().as_bytes()).await.ok();
        }
        let output = child.wait_with_output().await.map_err(failed)?;
        if let Some(reply) = parse(&output.stdout) {
            return Ok(reply);
        }
        if output.status.code() == Some(NOT_SIGNED_IN) {
            let message = format!("Run `gh auth login --hostname {}` where the hub runs.", self.domain);
            return Err(HostError { kind: HostErrorKind::NotSignedIn, message });
        }
        Err(unavailable("GitHub can't be reached."))
    }
}

pub(crate) fn unavailable(message: &str) -> HostError {
    HostError { kind: HostErrorKind::Unavailable, message: message.into() }
}

/// The status, the headers, an empty line and the body. It fails for these statuses too, so how it ended
/// doesn't matter if there is one.
fn parse(output: &[u8]) -> Option<Reply> {
    let mut rest = output;
    let mut line = || {
        let end = rest.iter().position(|byte| *byte == b'\n')?;
        let (line, after) = rest.split_at(end);
        rest = after.get(1..)?;
        Some(String::from_utf8_lossy(line).trim_end_matches('\r').to_owned())
    };
    let first = line()?;
    let status = first.strip_prefix("HTTP/")?.split(' ').nth(1)?.parse().ok()?;
    let mut headers = std::collections::BTreeMap::new();
    loop {
        let line = line()?;
        if line.is_empty() {
            break;
        }
        let (name, value) = line.split_once(':')?;
        headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
    }
    Some(Reply { status, headers, body: rest.to_vec() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_read_with_its_headers() {
        let reply = parse(b"HTTP/2.0 304 Not Modified\nEtag: W/\"a:b\"\r\nX-Limit: 5\r\n\r\n").unwrap();
        assert_eq!(
            (reply.status, reply.header("etag"), reply.number("x-limit")),
            (304, Some("W/\"a:b\""), Some(5))
        );
        assert_eq!(parse(b"HTTP/1.1 200 OK\nA: b\r\n\r\n{\n\n}").unwrap().body, b"{\n\n}");
    }

    #[test]
    fn half_an_answer_is_none() {
        for output in ["", "error connecting", "HTTP/2.0 200 OK", "HTTP/2.0 200 OK\nEtag: a\r\n"] {
            assert!(parse(output.as_bytes()).is_none(), "{output}");
        }
    }
}
