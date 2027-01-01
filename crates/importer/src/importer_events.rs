//! What the log says about this feature, and so what apps and the description of the API get.

use huxflux_store::Happened;
use serde::Serialize;
use utoipa::ToSchema;

use crate::importer_model::Import;

/// What happened with the import from the earlier version.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum ImportEvent {
    /// It began, got further or ended.
    #[serde(rename = "import.changed")]
    Changed(Option<Import>),
}

impl Happened for ImportEvent {}
