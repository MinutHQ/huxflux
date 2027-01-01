//! What the log says about this feature, and so what apps and the description of the API get.

use huxflux_store::Happened;
use serde::Serialize;
use utoipa::ToSchema;

use crate::{
    access_artifact_keys_model::ArtifactKey, access_connect_model::ConnectRequest,
    access_connections_model::OutsideAgent, access_model::Client,
    commands::remove_connection::CONNECTION_REMOVED,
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
    /// What an outside agent may do has changed, or its name or picture.
    #[serde(rename = "connection.changed")]
    ConnectionChanged(OutsideAgent),
    /// An outside agent signed out, or somebody came with its old access. It has to ask the user again to connect.
    #[serde(rename = "connection.signed_out")]
    ConnectionSignedOut {},
    /// An outside agent may not connect any more.
    #[serde(rename = "connection.removed")]
    ConnectionRemoved {},
    /// Another system asks whether it may connect.
    #[serde(rename = "connect_request.asked")]
    ConnectAsked(ConnectRequest),
    /// It doesn't wait for the user any more, because they decided or it took too long.
    #[serde(rename = "connect_request.ended")]
    ConnectEnded {},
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

/// Whether what an outside agent has open ends with this.
pub fn ends_visits(kind: &str) -> bool {
    [CONNECTION_REMOVED, "connection.signed_out"].contains(&kind)
}
