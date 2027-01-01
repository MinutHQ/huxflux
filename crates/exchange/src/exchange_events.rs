//! What the log says about this feature, and so what apps and the description of the API get.

use huxflux_kernel::{ArtifactId, ServerId};
use huxflux_store::Happened;
use serde::Serialize;
use utoipa::ToSchema;

use crate::exchange_model::Server;

/// What happened with other servers for artifacts.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum ExchangeEvent {
    /// Artifacts can go to this server.
    #[serde(rename = "artifact_server.connected")]
    Connected(Server),
    /// Artifacts no longer go to this server.
    #[serde(rename = "artifact_server.disconnected")]
    Disconnected { id: ServerId },
    /// An agent sends a version to another server.
    #[serde(rename = "artifact.push_planned")]
    PushPlanned { id: ArtifactId, server: ServerId, version: u32 },
    /// A version has arrived on another server.
    #[serde(rename = "artifact.pushed")]
    Pushed { id: ArtifactId, server: ServerId, version: u32 },
}

impl Happened for ExchangeEvent {}
