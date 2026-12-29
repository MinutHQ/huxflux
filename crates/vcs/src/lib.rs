//! What the rest of the runner knows about version control. Git is one of the systems that follow it.

mod vcs_folder;
mod vcs_standard;
mod vcs_systems;
mod vcs_tree;

pub use vcs_folder::PlainFolder;
pub use vcs_standard::{
    Capability, Change, ChangeKind, Description, Lines, NewWorkspace, Revision, State, VersionControl,
    Workspace, count_lines, is_within,
};
pub use vcs_systems::Systems;
