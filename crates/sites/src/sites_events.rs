//! What the log says about this feature, and so what apps and the description of the API get.

use huxflux_kernel::MachineId;
use huxflux_store::Happened;
use serde::Serialize;
use utoipa::ToSchema;

/// What happened with the sites that an agent may use in the user's Chrome.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum SiteEvent {
    /// The user lets this agent act as them on a site.
    #[serde(rename = "site.allowed")]
    Allowed { site: String, machine: MachineId },
    /// It may not any more.
    #[serde(rename = "site.forgotten")]
    Forgotten { site: String },
}

impl Happened for SiteEvent {}
