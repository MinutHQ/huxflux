//! What a machine knows about a repository before anybody works in it.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::RepositorySource;

/// Whether work could start in a folder. Fails with `folder_missing` or `folder_closed`.
pub const CHECK_FOLDER: &str = "check_folder";
pub const LIST_LINES: &str = "list_lines";

/// Content of `check_folder`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckFolder {
    /// The full path.
    pub folder: String,
}

/// Content of `list_lines`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListLines {
    pub repository: RepositorySource,
    /// Get what is new first. Without a copy on the machine, the list is always the newest.
    pub fetch: bool,
    /// What the name has to contain.
    pub text: String,
    pub limit: usize,
}

/// Where work can start in a repository.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct LineList {
    /// The main one first, and then those with the newest work.
    pub lines: Vec<RepositoryLine>,
    /// How many more there are than fit in the list.
    pub left_out: usize,
}

/// Such as a branch.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct RepositoryLine {
    /// As the `base` of a repository or a new chat, such as `develop` or `upstream/main`.
    pub name: String,
    /// Work starts here if nothing else is asked for.
    pub is_main: bool,
    /// Only this machine has it. Others can't start from there.
    pub only_here: bool,
    /// When its last work was saved, as Unix time in milliseconds. Missing if the machine has no copy.
    pub changed_at_ms: Option<i64>,
}
