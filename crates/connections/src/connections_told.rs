//! What the log says about this feature, and so what apps and the description of the API get.

use huxflux_store::Happened;
use serde::Serialize;
use serde_json::Value;
use utoipa::ToSchema;

pub(crate) const TOLD: &str = "connection.told";

/// What outside agents were told.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum ConnectionEvent {
    /// An outside agent was told this about its own work. The names are those that it subscribes to.
    #[serde(rename = "connection.told")]
    Told { name: String, data: Value },
}

impl Happened for ConnectionEvent {}
