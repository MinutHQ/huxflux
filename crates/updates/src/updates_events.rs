//! What the log says about this feature, and so what apps and the description of the API get.

use huxflux_store::Happened;
use serde::Serialize;
use utoipa::ToSchema;

pub(crate) const TOPIC: &str = "updates";

/// What happened with versions of Huxflux.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum UpdateEvent {
    /// Something in the state of updates is different, such as how far a download is.
    #[serde(rename = "updates.changed")]
    Changed {},
}

impl Happened for UpdateEvent {}
