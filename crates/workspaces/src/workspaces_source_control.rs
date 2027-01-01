use huxflux_protocol::UpdateWith;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// What the user prefers for every repository. What is left out has its default.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(default)]
pub struct SourceControl {
    /// Get the newest work of a repository before new work starts in it. That takes a moment and needs a connection.
    /// Without it, new work starts from what the machine has, if the base is there.
    pub fetch_first: bool,
    /// How a workspace gets the newest work of the line where it began, if the request doesn't say.
    pub update_with: UpdateWith,
}

impl Default for SourceControl {
    fn default() -> Self {
        Self { fetch_first: true, update_with: UpdateWith::Merge }
    }
}
