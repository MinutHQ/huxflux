use huxflux_kernel::{Error, MachineId, ProjectId, RepositoryId, Result, WorkspaceId};

use crate::workspaces_events::WorkspaceEvent;

use huxflux_protocol::{CopyFiles, Failure, RepositorySource, SavedFile};
use serde::Serialize;
use utoipa::ToSchema;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Repository {
    pub id: RepositoryId,
    pub name: String,
    pub url: Option<String>,
    /// Where new work starts if nothing else is asked for, such as `develop` or `upstream/main`. Without one, it is
    /// the main line of the repository.
    pub base: Option<String>,
    /// Where machines already had a copy. The others download their own.
    pub folders: Vec<RepositoryFolder>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct RepositoryFolder {
    pub machine: MachineId,
    pub folder: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceState {
    /// For work that began elsewhere, or whose place is gone. It is made once the agent has something to do.
    Planned,
    Preparing,
    Ready,
    Failed,
    Removing,
    Removed,
}

impl WorkspaceState {
    pub(crate) const ALL: [Self; 6] =
        [Self::Planned, Self::Preparing, Self::Ready, Self::Failed, Self::Removing, Self::Removed];

    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Planned => "planned",
            Self::Preparing => "preparing",
            Self::Ready => "ready",
            Self::Failed => "failed",
            Self::Removing => "removing",
            Self::Removed => "removed",
        }
    }

    pub(crate) const fn event(self) -> fn(Workspace) -> WorkspaceEvent {
        match self {
            Self::Planned => WorkspaceEvent::Planned,
            Self::Preparing => WorkspaceEvent::Preparing,
            Self::Ready => WorkspaceEvent::Ready,
            Self::Failed => WorkspaceEvent::Failed,
            Self::Removing => WorkspaceEvent::Removing,
            Self::Removed => WorkspaceEvent::Removed,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Workspace {
    pub id: WorkspaceId,
    pub machine: MachineId,
    pub repository: Option<RepositoryId>,
    /// What it is on now, such as a branch, whoever changed it.
    pub line: Option<String>,
    /// Why the work is away from the line for a moment, such as `rebase`.
    pub operation: Option<String>,
    pub base: Option<String>,
    /// The user's own folder, if it works directly in that. Nothing in it is ever removed.
    pub used_folder: Option<String>,
    pub state: WorkspaceState,
    /// Known once it has been ready.
    pub folder: Option<String>,
    /// Why it could not be prepared or removed.
    pub failure: Option<Failure>,
}

/// Where the finished work of a project comes together in one repository.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct ProjectLine {
    pub repository: RepositoryId,
    pub line: String,
    /// The one that has it. Missing until something was merged into it.
    pub machine: Option<MachineId>,
}

impl ProjectLine {
    /// Machines don't share lines yet, so work from elsewhere would make a second one with this name.
    pub(crate) fn check_machine(&self, machine: MachineId) -> Result<()> {
        if self.machine.is_none_or(|own| own == machine) {
            return Ok(());
        }
        let text = "The project's work in this repository is on another machine. Use a worker there.";
        Err(Error::conflict("line_elsewhere", text))
    }
}

/// Everything that happened in a workspace so far, not only what is there now.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, ToSchema)]
pub struct Work {
    /// Every line it was on, oldest first. Includes those of other folders that the agent made.
    pub lines: Vec<String>,
    pub published: Vec<Publication>,
    /// Unfinished work that Huxflux saved because its machine was about to be gone, newest first.
    pub saved: Vec<SavedCopy>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct SavedCopy {
    pub id: i64,
    /// Names of the commits, or another name for work without version control.
    pub pieces: Vec<String>,
    /// To download from the hub.
    pub file: SavedFile,
    pub at_ms: i64,
    /// When it is deleted, unless its worker still waits to go on with it.
    pub expires_at_ms: i64,
}

/// Work that was sent to a line at an address, such as by a push.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Publication {
    pub address: String,
    /// Its name there, which can differ from the one in the workspace.
    pub line: Option<String>,
    /// What the line pointed to each time, oldest first.
    pub commits: Vec<String>,
    pub first_at_ms: i64,
    pub last_at_ms: i64,
}

/// Without a repository, it is an empty folder.
#[derive(Clone, Debug, Default)]
pub struct NewWorkspace {
    pub repository: Option<RepositoryId>,
    pub line: Option<String>,
    /// Without one, work in a project starts from the project's own line, once it has one. Other work starts from the
    /// base of the repository.
    pub base: Option<String>,
    pub project: Option<ProjectId>,
    /// Work in the repository's folder on the machine, on the line that is open there.
    pub direct: bool,
    /// Start like another workspace on the same machine. `base` then only says what the work is meant for.
    pub copy: Option<CopyFiles>,
}

/// Work that began somewhere else, such as in an earlier version of this program.
#[derive(Clone, Debug, Default)]
pub struct EarlierWork {
    pub repository: Option<RepositoryId>,
    /// What the work is compared with.
    pub base: Option<String>,
    /// The one that has the work so far. It is only read, and may be gone.
    pub from: Option<String>,
    /// The new one, on which the work goes on.
    pub line: Option<String>,
}

/// The runner's answer to the last command about this workspace.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Reply {
    Prepared { folder: String },
    Removed,
    Failed(Failure),
}

pub(crate) fn after_reply(workspace: &Workspace, reply: Reply) -> Result<Workspace> {
    use WorkspaceState::{Failed, Preparing, Ready, Removed, Removing};
    let current = workspace.clone();
    Ok(match (workspace.state, reply) {
        (Preparing, Reply::Prepared { folder }) => {
            Workspace { state: Ready, folder: Some(folder), failure: None, ..current }
        }
        (Preparing, Reply::Failed(failure)) => Workspace { state: Failed, failure: Some(failure), ..current },
        (Removing, Reply::Removed) => Workspace { state: Removed, failure: None, ..current },
        // Still there, for example because it has changes that would be lost.
        (Removing, Reply::Failed(failure)) => {
            let state = if workspace.folder.is_some() { Ready } else { Failed };
            Workspace { state, failure: Some(failure), ..current }
        }
        (state, _) => {
            let text = format!("A workspace that is {} can't change like this.", state.as_str());
            return Err(Error::conflict("unexpected_reply", text));
        }
    })
}

/// Whether the line is called this, or this with a number because it was taken.
pub(crate) fn is_numbered(line: &str, wanted: &str) -> bool {
    line.strip_prefix(wanted).is_some_and(|rest| {
        rest.is_empty()
            || rest
                .strip_prefix('-')
                .is_some_and(|number| !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()))
    })
}

/// The address is passed to version control tools, some of which run commands for unusual addresses.
pub(crate) fn check_url(url: &str) -> Result<&str> {
    let url = url.trim();
    let invalid = || Error::invalid("invalid_url", "Use an https:// or ssh:// address, or user@host:path.");
    if url.starts_with('-') || url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(invalid());
    }
    let Some((scheme, rest)) = url.split_once("://") else {
        let is_ssh = url.split_once(':').is_some_and(|(host, path)| {
            !path.is_empty() && !path.starts_with(':') && host.contains('@') && !host.contains('/')
        });
        return match url.split('@').next() {
            _ if !is_ssh => Err(invalid()),
            Some(who) if who.to_lowercase().contains("%3a") => Err(ssh_password()),
            _ => Ok(url),
        };
    };
    let host = rest.split('/').next().unwrap_or_default();
    if !["https", "http", "ssh"].contains(&scheme) || host.is_empty() || host.starts_with('-') {
        return Err(invalid());
    }
    let (who, place) = host.rsplit_once('@').unwrap_or(("", host));
    // A password with a `/` ends the host too early, and its start looks like a port.
    let has_port = |(_, port): (&str, &str)| port.chars().all(|c| c.is_ascii_digit());
    let is_cut = !place.starts_with('[') && !place.split_once(':').is_none_or(has_port);
    if is_cut && !rest.contains('@') {
        return Err(invalid());
    }
    if scheme != "ssh" && (host.contains('@') || is_cut) {
        return Err(Error::invalid("password_in_url", "Remove the user name or password from the address."));
    }
    if is_cut || who.contains(':') || who.to_lowercase().contains("%3a") {
        return Err(ssh_password());
    }
    Ok(url)
}

fn ssh_password() -> Error {
    Error::invalid("password_in_url", "Remove the password from the address. SSH signs in with a key.")
}

/// Of a repository, as a list shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct RepositoryName {
    pub id: RepositoryId,
    pub name: String,
}

/// What a list shows of a workspace.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Place {
    pub repository: Option<RepositoryName>,
    pub line: Option<String>,
}

/// To look at a repository before it is added.
pub fn unknown_source(url: Option<&str>, folder: Option<&str>) -> Result<RepositorySource> {
    let url = url.map(check_url).transpose()?.map(ToOwned::to_owned);
    let folder = folder.map(check_folder).transpose()?.map(ToOwned::to_owned);
    if url.is_none() && folder.is_none() {
        return Err(Error::invalid("no_repository", "Say the address of the repository, or its folder."));
    }
    Ok(RepositorySource { id: RepositoryId::generate(), url, folder, without_fetch: false })
}

pub(crate) fn check_folder(folder: &str) -> Result<&str> {
    let is_windows = folder.as_bytes().get(1..3).is_some_and(|start| start == b":\\" || start == b":/");
    if folder.starts_with('/') || is_windows {
        // So that one folder is not saved in two ways.
        let trimmed = folder.trim_end_matches('/');
        return Ok(if trimmed.is_empty() { folder } else { trimmed });
    }
    Err(Error::invalid("invalid_folder", "Use the full path of the folder."))
}

pub(crate) fn repository_not_found() -> Error {
    Error::not_found("repository_not_found", "There is no such repository.")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace(state: WorkspaceState, folder: Option<&str>) -> Workspace {
        Workspace {
            id: WorkspaceId::generate(),
            machine: MachineId::generate(),
            repository: None,
            line: None,
            operation: None,
            base: None,
            used_folder: None,
            state,
            folder: folder.map(Into::into),
            failure: None,
        }
    }

    #[test]
    fn a_number_is_not_another_name() {
        for line in ["x/fix", "x/fix-2", "x/fix-10"] {
            assert!(is_numbered(line, "x/fix"), "{line}");
        }
        for line in ["x/fix-", "x/fix-it", "x/fix2", "x/fi", "fix"] {
            assert!(!is_numbered(line, "x/fix"), "{line}");
        }
    }

    #[test]
    fn every_state_and_reply_is_decided() {
        use WorkspaceState::{Failed, Planned, Preparing, Ready, Removed, Removing};
        let replies = || {
            let failure = Failure { code: "unsaved_changes".into(), message: String::new() };
            [Reply::Prepared { folder: "/w".into() }, Reply::Removed, Reply::Failed(failure)]
        };
        let table = [
            (Planned, None, [None; 3]),
            (Preparing, None, [Some(Ready), None, Some(Failed)]),
            (Removing, Some("/w"), [None, Some(Removed), Some(Ready)]),
            (Removing, None, [None, Some(Removed), Some(Failed)]),
            (Ready, Some("/w"), [None; 3]),
            (Failed, None, [None; 3]),
            (Removed, None, [None; 3]),
        ];
        for (state, folder, expected) in table {
            for (reply, expected) in replies().into_iter().zip(expected) {
                let next = after_reply(&workspace(state, folder), reply.clone()).ok();
                assert_eq!(next.map(|next| next.state), expected, "{state:?} {folder:?} {reply:?}");
            }
        }
    }

    #[test]
    fn only_plain_addresses_without_passwords_are_accepted() {
        for good in [
            "https://example.com/a/b.git",
            "ssh://git@example.com/a",
            "ssh://git@example.com:22/a:b@c",
            "ssh://example.com:22/a",
            "git@example.com:a/b.git",
            "git@example.com:a%3Ab@c",
            "https://example.com:8443/@a/b",
            "ssh://git@[::1]:22/a@b",
            "https://[fd00::1]/a@b",
        ] {
            assert_eq!(check_url(good).ok(), Some(good));
        }
        for bad in [
            "",
            "--upload-pack=x",
            "ext::sh -c x",
            "ext::sh",
            "file:///etc",
            "/home/me/repo",
            "https://",
            "ssh://-oProxyCommand=x/a",
            "a@b::x",
            "https://example.com:port/a",
        ] {
            assert_eq!(check_url(bad).map_err(|error| error.code()), Err("invalid_url"), "{bad}");
        }
        for secret in [
            "https://me:token@example.com/a",
            "ssh://me:secret@example.com/a",
            "ssh://me:sec@ret@example.com:22/a",
            "ssh://:secret@example.com/a",
            "ssh://me%3Asecret@example.com/a",
            "me%3Asecret@example.com:a/b",
            "me%3asec@ret@example.com:a/b",
            "https://me:sec/ret@example.com/a",
            "ssh://me:sec/ret@example.com/a",
            "ssh://me@work:sec/r/et@example.com/a",
        ] {
            assert_eq!(check_url(secret).map_err(|error| error.code()), Err("password_in_url"), "{secret}");
        }
    }

    #[test]
    fn folders_need_a_full_path() {
        for good in ["/home/me/app", "C:\\code\\app", "C:/code"] {
            assert!(check_folder(good).is_ok(), "{good}");
        }
        assert_eq!(check_folder("/home/me/app//").ok(), Some("/home/me/app"));
        for bad in ["", "app", "./app", "~/app", "å:"] {
            assert!(check_folder(bad).is_err(), "{bad}");
        }
    }
}
