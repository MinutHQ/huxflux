//! What the log says about this feature, and so what apps and the description of the API get.

use huxflux_store::Happened;
use serde::Serialize;
use utoipa::ToSchema;

/// What happened with the list of what waits for the user.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum AttentionEvent {
    /// Load the list again. It has the keys of what came and went, and how many there are now.
    #[serde(rename = "needs_you.changed")]
    Changed { added: Vec<String>, removed: Vec<String>, count: usize },
}

impl Happened for AttentionEvent {}
