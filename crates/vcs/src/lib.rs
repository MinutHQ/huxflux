//! What the rest of the runner knows about version control, whichever system is used.

mod vcs_folder;
mod vcs_standard;
mod vcs_systems;
mod vcs_text;
mod vcs_tree;

pub use huxflux_protocol::{Change, ChangeKind, Lines, Moment, RepositoryLine, UpdateWith, UpdatedWork};
pub use vcs_folder::PlainFolder;
pub use vcs_standard::{
    AgentAccess, Beginning, Capability, CurrentLine, Description, Home, Locked, Merge, Merged, NewWorkspace,
    Published, Revision, State, Unsaved, VersionControl, Workspace,
};
pub use vcs_systems::Systems;
pub use vcs_text::{count_lines, is_within};
