//! What the rest of the runner knows about version control, whichever system is used.

mod vcs_folder;
mod vcs_standard;
mod vcs_systems;
mod vcs_tree;

pub use huxflux_protocol::{Change, ChangeKind, Lines};
pub use vcs_folder::PlainFolder;
pub use vcs_standard::{
    AgentAccess, Beginning, Capability, CurrentLine, Description, Locked, Merge, Merged, NewWorkspace,
    Published, Rescued, Revision, State, Unsaved, VersionControl, Workspace, count_lines, is_within,
};
pub use vcs_systems::Systems;
