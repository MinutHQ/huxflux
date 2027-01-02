//! What the log says about this feature, and so what apps and the description of the API get.

use huxflux_kernel::{AgentId, ProjectId, TaskId};
use huxflux_store::Happened;
use serde::Serialize;
use utoipa::ToSchema;

use crate::{tasks_checks::Check, tasks_model::Comment, tasks_state::TaskState};

/// What happened with tasks.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum TaskEvent {
    /// There is a new task.
    #[serde(rename = "task.created")]
    Created(TaskNews),
    /// A task has changed.
    #[serde(rename = "task.changed")]
    Changed(TaskNews),
    /// A task is right before this one on the board now, or at the end.
    #[serde(rename = "task.moved")]
    Moved { id: TaskId, before: Option<TaskId> },
    /// There is a new comment.
    #[serde(rename = "task.comment_added")]
    CommentAdded(Comment),
    /// How the check of its result is going.
    #[serde(rename = "task.check_changed")]
    CheckChanged(Check),
}

impl Happened for TaskEvent {}

/// Without its text, which can be long.
#[derive(Clone, Debug, Serialize, ToSchema)]
pub struct TaskNews {
    pub id: TaskId,
    pub number: u32,
    pub title: String,
    pub project: Option<ProjectId>,
    pub state: TaskState,
    pub worker: Option<AgentId>,
    /// The names of the fields that changed. Empty if that is something else, such as what it waits for.
    pub changed: Vec<String>,
}
