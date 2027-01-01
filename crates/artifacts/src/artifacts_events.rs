//! What the log says about this feature, and so what apps and the description of the API get.

use huxflux_commonartifacts::Rights;
use huxflux_kernel::{AgentId, ArtifactId, CommentId, EntryId};
use huxflux_store::Happened;
use serde::Serialize;
use utoipa::ToSchema;

use crate::{
    artifacts_model::{Artifact, Comment},
    commands::give_artifact::{Gift, Receiver},
};

/// What happened with artifacts.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum ArtifactEvent {
    /// There is a new artifact.
    #[serde(rename = "artifact.created")]
    Created(Artifact),
    /// An artifact has a new version.
    #[serde(rename = "artifact.versioned")]
    Versioned(Artifact),
    /// An artifact is gone.
    #[serde(rename = "artifact.removed")]
    Removed { id: ArtifactId, agent: Option<AgentId> },
    /// The content of one version is gone.
    #[serde(rename = "artifact.version_deleted")]
    VersionDeleted { id: ArtifactId, hash: String },
    /// What agents may do with it. What didn't change is missing.
    #[serde(rename = "artifact.access_changed")]
    AccessChanged { id: ArtifactId, agents: Option<Rights>, home_agents: Option<Rights> },
    /// The user gave it to an agent or a project, or took it back.
    #[serde(rename = "artifact.given")]
    Given { id: ArtifactId, receiver: Receiver, gift: Gift },
    /// What was only a copy from another server is gone. Load it again.
    #[serde(rename = "artifact.copy_dropped")]
    CopyDropped { id: ArtifactId },
    /// Something was saved in one of its collections.
    #[serde(rename = "artifact.data_changed")]
    DataChanged { collection: String },
    /// There is a new comment.
    #[serde(rename = "artifact.commented")]
    Commented(Comment),
    /// A comment was edited or resolved.
    #[serde(rename = "artifact.comment_changed")]
    CommentChanged(Comment),
    /// A comment is gone.
    #[serde(rename = "artifact.comment_removed")]
    CommentRemoved { id: CommentId },
    /// The user's comments went to the agent that made it.
    #[serde(rename = "artifact.comments_sent")]
    CommentsSent { message: EntryId, sent_at_ms: i64 },
}

impl Happened for ArtifactEvent {}
