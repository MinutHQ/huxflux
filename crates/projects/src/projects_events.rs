//! What the log says about this feature, and so what apps and the description of the API get.

use huxflux_kernel::{AgentId, ProjectId};
use huxflux_store::Happened;
use serde::Serialize;
use utoipa::ToSchema;

use crate::projects_model::ProjectState;

/// What happened with projects.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum ProjectEvent {
    /// There is a new project.
    #[serde(rename = "project.created")]
    Created(ProjectNews),
    /// A project has changed.
    #[serde(rename = "project.changed")]
    Changed(ProjectNews),
    /// The user pinned it, or no longer.
    #[serde(rename = "project.pinned_changed")]
    PinnedChanged { pinned_at_ms: Option<i64> },
}

impl Happened for ProjectEvent {}

/// Load the project for everything else.
#[derive(Clone, Debug, Serialize, ToSchema)]
pub struct ProjectNews {
    pub id: ProjectId,
    pub name: String,
    pub state: ProjectState,
    pub leader: AgentId,
    pub has_proposal: bool,
}
