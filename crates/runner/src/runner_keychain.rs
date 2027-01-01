//! Lets a harness with limits use the login that it keeps in the Mac's Keychain. This is the only login that Huxflux
//! ever passes on: to the program it belongs to, through memory, without keeping or reporting any of it.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use huxflux_hux::{KeychainAnswer, KeychainAsked, LOCKED, NO_SUCH_ENTRY};
use huxflux_kernel::Result;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    process::{Child, Command},
    time::timeout,
};

/// The stand-in asks for no more than one short line.
pub(crate) const MAX_ASKED: u64 = 16 * 1024;
const MAX_VALUE: u64 = 1024 * 1024;
/// `security` cuts a longer line of its input. A login must never be in a command line, so a longer one is refused.
const MAX_LINE: usize = 4032;
/// It can ask the user to unlock the Keychain.
const PATIENCE: Duration = Duration::from_secs(30);
const REFUSED: u8 = huxflux_hux::FAILED;

/// The entries that one program may use.
pub(crate) struct Keychain {
    /// The system's own program, by its full path.
    program: PathBuf,
    home: PathBuf,
    account: String,
    /// What the harness asks for, and the entry that is meant.
    names: BTreeMap<String, String>,
}

impl Keychain {
    /// `None` if the user's name isn't one that can be passed on safely. Then the harness finds no login.
    pub(crate) async fn open(
        program: &Path,
        home: &Path,
        names: BTreeMap<String, String>,
    ) -> Result<Option<Self>> {
        let output = Command::new("/usr/bin/id").arg("-un").output().await?;
        let account = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        let is_plain =
            !account.is_empty() && account.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
        Ok(is_plain.then(|| Self { program: program.into(), home: home.into(), account, names }))
    }

    /// What one line of a program's stand-in gets.
    pub(crate) async fn answer(&self, line: &[u8]) -> KeychainAnswer {
        let asked = serde_json::from_slice(line);
        let name = match &asked {
            Ok(KeychainAsked::Read { name } | KeychainAsked::Replace { name, .. }) => self.names.get(name),
            Err(_) => None,
        };
        let (Ok(asked), Some(name)) = (asked, name) else {
            return refused(REFUSED, "With limits, only the login of this coding agent can be used.");
        };
        let done = match asked {
            KeychainAsked::Read { .. } => self.read(name).await.map(KeychainAnswer::Value),
            KeychainAsked::Replace { value, .. } => {
                self.replace(name, &value).await.map(|()| KeychainAnswer::Replaced)
            }
        };
        done.unwrap_or_else(|refusal| refusal)
    }

    async fn read(&self, name: &str) -> std::result::Result<String, KeychainAnswer> {
        let mut child =
            self.start(&["find-generic-password", "-a", &self.account, "-w", "-s", name], true)?;
        let Some(output) = child.stdout.take() else { return Err(unclear()) };
        let mut value = Vec::new();
        let reading = async {
            output.take(MAX_VALUE).read_to_end(&mut value).await?;
            child.wait().await
        };
        let status = timeout(PATIENCE, reading).await;
        done(&status)?;
        let value = String::from_utf8(value).map_err(|_| unclear())?;
        Ok(value.strip_suffix('\n').unwrap_or(&value).to_owned())
    }

    /// Only an entry that is there. Otherwise a program could bring back a login that the user signed out of.
    async fn replace(&self, name: &str, value: &str) -> std::result::Result<(), KeychainAnswer> {
        let is_hexadecimal =
            value.len().is_multiple_of(2) && value.bytes().all(|byte| byte.is_ascii_hexdigit());
        if value.is_empty() || !is_hexadecimal {
            return Err(refused(REFUSED, "This can't be a login."));
        }
        let line = format!("add-generic-password -U -a \"{}\" -s \"{name}\" -X \"{value}\"\n", self.account);
        if line.len() > MAX_LINE {
            return Err(refused(REFUSED, "This login is too long to be replaced with limits."));
        }
        let mut child = self.start(&["find-generic-password", "-a", &self.account, "-s", name], false)?;
        done(&timeout(PATIENCE, child.wait()).await)?;
        let mut child = self.start(&["-i"], false)?;
        let Some(mut input) = child.stdin.take() else { return Err(unclear()) };
        let writing = async {
            input.write_all(line.as_bytes()).await?;
            drop(input);
            child.wait().await
        };
        done(&timeout(PATIENCE, writing).await)
    }

    fn start(&self, arguments: &[&str], is_read: bool) -> std::result::Result<Child, KeychainAnswer> {
        let input = if arguments == ["-i"] { Stdio::piped() } else { Stdio::null() };
        let output = if is_read { Stdio::piped() } else { Stdio::null() };
        Command::new(&self.program)
            .args(arguments)
            .env_clear()
            .env("HOME", &self.home)
            .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
            .stdin(input)
            .stdout(output)
            // What it says there could repeat a part of its input.
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .map_err(|_| unclear())
    }
}

type Status = std::result::Result<std::io::Result<std::process::ExitStatus>, tokio::time::error::Elapsed>;

fn done(status: &Status) -> std::result::Result<(), KeychainAnswer> {
    match status {
        Ok(Ok(status)) if status.success() => Ok(()),
        Ok(Ok(status)) if status.code() == Some(NO_SUCH_ENTRY.into()) => {
            Err(refused(NO_SUCH_ENTRY, "The specified item could not be found in the keychain."))
        }
        Ok(Ok(status)) if status.code() == Some(LOCKED.into()) => {
            Err(refused(LOCKED, "The Keychain is locked."))
        }
        Err(_) => Err(refused(LOCKED, "The Keychain gave no answer in time.")),
        _ => Err(unclear()),
    }
}

fn unclear() -> KeychainAnswer {
    refused(REFUSED, "The Keychain refused it.")
}

fn refused(code: u8, why: &str) -> KeychainAnswer {
    KeychainAnswer::Refused(code, why.into())
}
