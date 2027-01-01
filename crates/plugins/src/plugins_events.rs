//! What the log says about this feature, and so what apps and the description of the API get.

use huxflux_store::Happened;
use serde::Serialize;
use utoipa::ToSchema;

/// What happened with plugins.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum PluginEvent {
    /// A plugin was added or changed, or runs differently.
    #[serde(rename = "plugin.changed")]
    Changed { is_on: bool, is_running: bool, problem: Option<String> },
    /// A plugin is gone.
    #[serde(rename = "plugin.removed")]
    Removed {},
}

impl Happened for PluginEvent {}
