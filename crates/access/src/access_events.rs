//! What the log says about this feature, and so what apps and the description of the API get.

use huxflux_store::Happened;
use serde::Serialize;
use utoipa::ToSchema;

use crate::{
    access_artifact_keys_model::ArtifactKey, access_bots_model::Link, access_connections_model::OutsideAgent,
    access_model::Client,
};

/// What happened with apps, outside agents and keys.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum AccessEvent {
    /// An app was paired.
    #[serde(rename = "client.added")]
    ClientAdded(Client),
    /// This app may not connect any more.
    #[serde(rename = "client.removed")]
    ClientRemoved {},
    /// An outside agent may connect.
    #[serde(rename = "connection.added")]
    ConnectionAdded(OutsideAgent),
    /// What an outside agent may do has changed, or its name.
    #[serde(rename = "connection.changed")]
    ConnectionChanged(OutsideAgent),
    /// An outside agent may not connect any more.
    #[serde(rename = "connection.removed")]
    ConnectionRemoved {},
    /// The user has linked another system.
    #[serde(rename = "link.added")]
    LinkAdded(Link),
    /// This system isn't linked any more, and its bots may not connect.
    #[serde(rename = "link.removed")]
    LinkRemoved {},
    /// There is a new key for artifacts.
    #[serde(rename = "artifact_key.added")]
    ArtifactKeyAdded(ArtifactKey),
    /// What a key for artifacts opens has changed, or its name.
    #[serde(rename = "artifact_key.changed")]
    ArtifactKeyChanged(ArtifactKey),
    /// A key for artifacts no longer works.
    #[serde(rename = "artifact_key.removed")]
    ArtifactKeyRemoved {},
}

impl Happened for AccessEvent {}
