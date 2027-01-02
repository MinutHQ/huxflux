//! What the log says about this feature, and so what apps and the description of the API get.

use huxflux_store::Happened;
use serde::Serialize;
use utoipa::ToSchema;

use crate::{remote_model::State, remote_outside_model::Outside};

/// What happened with reaching this hub from elsewhere.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum RemoteEvent {
    /// Whether the hub can be reached through its relay.
    #[serde(rename = "remote.changed")]
    Changed(State),
    /// The user chose a relay, or none.
    #[serde(rename = "remote.relay_set")]
    RelaySet { relay: Option<String> },
    /// The user turned the address for everyone on or off.
    #[serde(rename = "remote.outside_set")]
    OutsideSet { on: bool },
    /// The address for everyone has changed, or how it is going.
    #[serde(rename = "remote.outside_changed")]
    OutsideChanged(Outside),
}

impl Happened for RemoteEvent {}
