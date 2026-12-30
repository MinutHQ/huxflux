//! What the rest of the runner knows about version control, whichever system is used.

mod vcs_folder;
mod vcs_standard;
mod vcs_systems;
mod vcs_tree;

pub use vcs_folder::PlainFolder;
pub use vcs_standard::{
    Beginning, Capability, Change, ChangeKind, CurrentLine, Description, Lines, NewWorkspace, Published,
    Revision, State, VersionControl, Workspace, count_lines, is_within,
};
pub use vcs_systems::Systems;
