use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use async_trait::async_trait;
use huxflux_kernel::{Error, Result};
use huxflux_protocol::{Change, Moment, RepositoryLine, UpdateWith, UpdatedWork};
use serde::{Deserialize, Serialize};

/// A system for version control. Every system must pass the suite in `testkit::version_control`.
///
/// A failed read is an error, never an empty answer. Every operation ends within a time limit.
#[async_trait]
pub trait VersionControl: Send + Sync + 'static {
    fn describe(&self) -> Description;

    /// Is this the top folder of a repository of this system?
    async fn detect(&self, folder: &Path) -> Result<bool>;

    /// After a failure, there is nothing at `folder`.
    async fn download(&self, _url: &str, _folder: &Path) -> Result<()> {
        Err(self.missing(Capability::Download))
    }

    /// Gets what is new at the address that the repository came from, if any, and where `base` comes from.
    async fn fetch(&self, _repository: &Path, _base: Option<&str>) -> Result<()> {
        Err(self.missing(Capability::Download))
    }

    /// Fails with `folder_exists` if something else is already at `workspace.folder`.
    /// Repeating it after an interruption finishes the job. If it had finished, nothing changes.
    async fn create_workspace(&self, workspace: &Workspace, new: &NewWorkspace) -> Result<()>;

    /// Makes the user's own folder at `workspace.folder` a workspace, as it is now. Changes nothing in it.
    /// The work is compared with `base`, or with how the folder is now if there is no such line.
    async fn use_folder(&self, workspace: &Workspace, base: Option<&str>) -> Result<()>;

    /// A folder from `use_folder` is kept as it is. Otherwise, fails with `unsaved_changes` if work would be lost, unless `discard_changes` is true.
    /// Succeeds if there is nothing to remove.
    async fn remove_workspace(&self, workspace: &Workspace, discard_changes: bool) -> Result<()>;

    async fn state(&self, workspace: &Workspace) -> Result<State>;

    /// Must be quick, because it is read after every change to one of the `line_files`.
    async fn current_line(&self, _workspace: &Workspace) -> Result<CurrentLine> {
        Err(self.missing(Capability::Lines))
    }

    /// A name for a new line that nobody uses, here or where the repository came from. It is `wanted`, with a number
    /// if that is taken.
    async fn free_line(&self, _repository: &Path, wanted: &str) -> Result<String> {
        Ok(wanted.to_owned())
    }

    /// Gives the line that was made for this workspace a better name, as `free_line` does. Does nothing and returns
    /// `None` if others may know it already, or if it isn't the current line under the name we gave it.
    async fn rename_line(&self, _workspace: &Workspace, _wanted: &str) -> Result<Option<String>> {
        Err(self.missing(Capability::Lines))
    }

    /// One of these files changes, appears or disappears whenever the current line does, whoever changed it.
    /// If the workspace is gone, they are the ones that show that it is back.
    async fn line_files(&self, _workspace: &Workspace) -> Result<Vec<PathBuf>> {
        Err(self.missing(Capability::Lines))
    }

    /// Puts work from here into another line. Changes no files in any workspace, and nothing at all if there are
    /// conflicts or it is interrupted. If the line has the work already, it succeeds and changes nothing.
    async fn merge(&self, _workspace: &Workspace, _merge: &Merge) -> Result<Merged> {
        Err(self.missing(Capability::Merge))
    }

    /// Brings the newest work of the line where a workspace began into its own, also from where the repository came from.
    /// All of it must be saved first. Conflicts change nothing, and no file is ever half done.
    async fn update(&self, _workspace: &Workspace, _with: UpdateWith) -> Result<UpdatedWork> {
        Err(self.missing(Capability::Update))
    }

    /// The same for all workspaces that share their lines, so that two of them aren't updated at once.
    async fn repository(&self, workspace: &Workspace) -> Result<PathBuf> {
        Ok(workspace.folder.clone())
    }

    /// Puts everything that isn't ignored into the next revision. Fails with `nothing_to_commit` if there is nothing new.
    /// Returns the repository's checks, if any, for `sh`. Only run them with the limits of the agent: it can have written them.
    async fn prepare_commit(&self, _workspace: &Workspace) -> Result<Option<String>> {
        Err(self.missing(Capability::Commit))
    }

    /// Saves what is in the next revision now. Runs nothing that the repository names.
    async fn commit_prepared(&self, _workspace: &Workspace, _message: &str) -> Result<Revision> {
        Err(self.missing(Capability::Commit))
    }

    /// Saves everything that isn't ignored as one revision, without any checks.
    async fn commit(&self, workspace: &Workspace, message: &str) -> Result<Revision> {
        self.prepare_commit(workspace).await?;
        self.commit_prepared(workspace, message).await
    }

    /// Sends the current line to where the repository came from. Never replaces the work of others there: that fails
    /// with `behind`. It does replace what `update` has written anew. If everything is there already, it succeeds.
    async fn publish(&self, _workspace: &Workspace) -> Result<Published> {
        Err(self.missing(Capability::Publish))
    }

    /// What was sent elsewhere from this workspace, by any program, since it was made. Leaves out the work of others,
    /// also if it was sent from the same repository. An address holds no password.
    async fn published(&self, _workspace: &Workspace) -> Result<Vec<Published>> {
        Err(self.missing(Capability::Publish))
    }

    /// Like `line_files`, for `published`. It may miss work that was sent to a line with an unusual name, so read it
    /// again when the agent stops working too.
    async fn published_files(&self, _workspace: &Workspace) -> Result<Vec<PathBuf>> {
        Err(self.missing(Capability::Publish))
    }

    /// Other folders with work from the same repository, except the repository's own.
    async fn other_folders(&self, _workspace: &Workspace) -> Result<Vec<PathBuf>> {
        Err(self.missing(Capability::Publish))
    }

    /// How the work in one of the `other_folders` began. Missing if this isn't known.
    async fn beginning(&self, _workspace: &Workspace, _folder: &Path) -> Result<Option<Beginning>> {
        Err(self.missing(Capability::Publish))
    }

    /// Keeps a copy of the files as they are now, for as long as the workspace exists. Does nothing if there is one with
    /// this name. Leaves out ignored files and new ones that are very large.
    async fn save(&self, _workspace: &Workspace, _name: &str) -> Result<()> {
        Err(self.missing(Capability::Save))
    }

    /// Makes the files as they were in `saved`, and first keeps those of now as `keep_as`. Changes nothing if that would
    /// touch a file that isn't kept. Lines and revisions stay as they are.
    async fn restore(&self, _workspace: &Workspace, _saved: &str, _keep_as: &str) -> Result<()> {
        Err(self.missing(Capability::Save))
    }

    /// Makes a workspace that starts like another one was in `saved`: on the same revision, with the same files and the
    /// same base. What wasn't in a revision there isn't in one here. Otherwise like `create_workspace`.
    async fn copy_workspace(
        &self,
        _from: &Workspace,
        _saved: &str,
        _workspace: &Workspace,
        _line: Option<&str>,
    ) -> Result<()> {
        Err(self.missing(Capability::Save))
    }

    /// What would be lost with this copy, because it is nowhere else. Fails rather than missing some of it.
    async fn unsaved(&self, _workspace: &Workspace) -> Result<Unsaved> {
        Err(self.missing(Capability::Save))
    }

    /// Puts the `pieces` into one file, for people without this system's help. Returns the ending for its name.
    async fn pack(&self, _workspace: &Workspace, _unsaved: &Unsaved, _file: &Path) -> Result<&'static str> {
        Err(self.missing(Capability::Save))
    }

    /// A new workspace with the work of another one, from files that `pack` made. The first has the unfinished files.
    /// Older work of this workspace is replaced, that of others never. A failure leaves nothing.
    async fn bring_back(
        &self,
        _workspace: &Workspace,
        _new: &NewWorkspace,
        _was: &Moment,
        _files: &[PathBuf],
    ) -> Result<()> {
        Err(self.missing(Capability::Save))
    }

    /// How the files differ from `base`, sorted by path. `paths` are files or folders to limit it to.
    /// A renamed file counts as renamed only if both its paths are among them.
    async fn changes(
        &self,
        workspace: &Workspace,
        base: &Revision,
        paths: Option<&[String]>,
    ) -> Result<Vec<Change>>;

    /// Which of these folders inside the workspace only hold files that never count as changes.
    async fn ignored(&self, _workspace: &Workspace, _folders: &[String]) -> Result<Vec<String>> {
        Ok(Vec::new())
    }

    /// What else decides which files have changed. If one of these does, all must be read again.
    async fn change_files(&self, _workspace: &Workspace) -> Result<Vec<PathBuf>> {
        Ok(Vec::new())
    }

    /// Does this file in the workspace decide which others are ignored?
    fn sets_rules(&self, _path: &str) -> bool {
        false
    }

    /// What an agent that sees only this workspace needs besides its folder to work with this system.
    async fn agent_access(&self, _workspace: &Workspace) -> Result<AgentAccess> {
        Ok(AgentAccess::default())
    }

    /// The files in the workspace without the ignored ones, in no order. Stops after `most`. Can name a file that was
    /// deleted, or a folder that is a repository of its own.
    async fn files(&self, workspace: &Workspace, most: usize) -> Result<Vec<String>>;

    /// The files that a workspace made now would have, like `files`. Works on the repository, whose folder may hold no
    /// files itself.
    async fn repository_files(
        &self,
        repository: &Path,
        base: Option<&str>,
        most: usize,
    ) -> Result<Vec<String>>;

    /// Where work can start in this repository, in no order. Changes nothing and asks nobody else.
    async fn lines(&self, _repository: &Path) -> Result<Vec<RepositoryLine>> {
        Err(self.missing(Capability::Lines))
    }

    /// The same for a repository that isn't here. `anywhere` is a folder that exists.
    async fn lines_at(&self, _url: &str, _anywhere: &Path) -> Result<Vec<RepositoryLine>> {
        Err(self.missing(Capability::Download))
    }

    /// The repository that has this folder somewhere inside. None if there is none, or if the folder is gone.
    async fn home(&self, _folder: &Path) -> Result<Option<Home>> {
        Ok(None)
    }

    fn can(&self, capability: Capability) -> bool {
        self.describe().capabilities.contains(&capability)
    }

    fn missing(&self, capability: Capability) -> Error {
        let text = format!("{} can't do this: {capability:?}.", self.describe().title);
        Error::conflict("not_supported", text)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Description {
    /// Used in settings and saved data, so it never changes.
    pub name: &'static str,
    pub title: &'static str,
    /// What users of this system call a line, such as "branch".
    pub line_word: Option<&'static str>,
    pub capabilities: &'static [Capability],
}

/// Ask for these instead of asking which system it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Capability {
    /// Work can have a name of its own, such as a branch.
    Lines,
    Download,
    /// Work can be saved with a message.
    Commit,
    /// Work can be sent to another place, where others see it.
    Publish,
    /// Work on one line can be put into another.
    Merge,
    /// The newest work of the line where it began can be brought in.
    Update,
    /// The files can be kept as they are at one moment, and go back to that.
    Save,
}

/// Where a workspace is.
#[derive(Clone, Debug)]
pub struct Workspace {
    /// What the agent works in.
    pub folder: PathBuf,
    /// For the system's own notes. Belongs to this workspace only.
    pub notes: PathBuf,
}

/// Files and folders outside a workspace, or closed parts of it.
#[derive(Clone, Debug, Default)]
pub struct AgentAccess {
    pub read: Vec<PathBuf>,
    pub change: Vec<PathBuf>,
    /// Could make this system run something, so the agent may only read them. If one is missing, it is made with this
    /// content, or as a folder.
    pub protect: Vec<(PathBuf, Option<&'static str>)>,
    pub locked: Vec<Locked>,
    pub environment: BTreeMap<String, String>,
}

/// A file that an agent only reads, in a folder that it can't change, and that this system locks all the same.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Locked {
    pub file: PathBuf,
    /// Made next to it for a moment.
    pub lock: PathBuf,
    /// Where new content is written first. Stays closed, because the agent would lose what it writes there.
    pub draft: PathBuf,
}

#[derive(Clone, Debug)]
pub struct NewWorkspace {
    pub repository: PathBuf,
    /// Ignored by systems without lines. `current_line` tells what was used.
    pub line: Option<String>,
    /// Where to start: a line or a revision. By default, the repository's main line.
    pub base: Option<String>,
    /// Begin with the work on this line instead, if it is still there. `base` is what the work is compared with.
    pub from: Option<String>,
}

/// The repository of a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Home {
    /// Of the files that the folder belongs to. That can be a worktree.
    pub top: PathBuf,
    /// Where the repository itself is.
    pub repository: PathBuf,
    /// Where it came from, without a password.
    pub address: Option<String>,
    /// Missing if the work is on no line.
    pub line: Option<String>,
    pub is_main_line: bool,
}

/// Has a meaning only to the system it came from.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Revision(pub String);

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct State {
    /// The newest saved revision.
    pub revision: Revision,
    /// What this work is compared with.
    pub base: Revision,
    /// Everything is saved.
    pub clean: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct CurrentLine {
    /// Missing if the work is on no line, such as after opening an old revision.
    pub name: Option<String>,
    /// Why the work is away from this line for a moment, such as `rebase`.
    pub operation: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Merge {
    /// Must be part of the work here. Without it, everything, and then all of it must be saved.
    pub revision: Option<Revision>,
    /// The line that gets the work. No workspace may be on it.
    pub into: String,
    /// The line or revision where `into` starts, if there is no such line yet.
    pub start: Option<String>,
    pub message: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Merged {
    Done {
        work: Revision,
        /// What the line points to now.
        result: Revision,
    },
    /// The files that both sides changed, sorted.
    Conflicts(Vec<String>),
}

/// Work that is on one line at one address.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Published {
    pub address: String,
    /// Its name there, which can differ from the one here.
    pub line: Option<String>,
    /// What the line pointed to each time, newest first. Not every revision in between.
    pub revisions: Vec<Revision>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Unsaved {
    /// Each has a different history. The same work always has the same name.
    pub pieces: Vec<Revision>,
    /// Files and folders that can't be saved, such as very large ones.
    pub left_out: Vec<String>,
    /// For `bring_back`. Missing if there is no work yet.
    pub now: Option<Moment>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Beginning {
    /// In whole seconds, because some systems save no more.
    pub at_ms: i64,
    /// It is inside the workspace, or started from work that was made there.
    pub from_here: bool,
}
