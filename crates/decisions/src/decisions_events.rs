//! What the log says about this feature, and so what apps and the description of the API get.

use huxflux_store::Happened;
use serde::Serialize;
use utoipa::ToSchema;

use crate::decisions_model::Connection;

/// What happened with the model that decides for the user.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum DeciderEvent {
    /// It was connected, changed or removed, or it has a problem.
    #[serde(rename = "decider.changed")]
    Changed { connection: Option<Connection> },
}

impl Happened for DeciderEvent {}
