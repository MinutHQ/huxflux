//! What the log says about this feature, and so what apps and the description of the API get.

use huxflux_kernel::CommandId;
use huxflux_protocol::{KnownHarnesses, KnownIsolation};
use huxflux_store::Happened;
use serde::Serialize;
use utoipa::ToSchema;

/// What happened with machines.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum MachineEvent {
    /// There is a new machine.
    #[serde(rename = "machine.paired")]
    Paired { name: String },
    /// A machine is there.
    #[serde(rename = "machine.connected")]
    Connected { connection: u64, events_lost: bool },
    /// A machine can't be reached.
    #[serde(rename = "machine.disconnected")]
    Disconnected {},
    /// A machine sleeps, and wakes when it is needed.
    #[serde(rename = "machine.asleep")]
    Asleep {},
    /// A machine doesn't belong to the hub any more.
    #[serde(rename = "machine.removed")]
    Removed {},
    /// Which coding agents it has.
    #[serde(rename = "machine.harnesses_changed")]
    HarnessesChanged(KnownHarnesses),
    /// How it can keep agents away from the rest of it.
    #[serde(rename = "machine.isolation_changed")]
    IsolationChanged(KnownIsolation),
    /// For the hub itself. A machine has something to do.
    #[serde(rename = "machine.command_queued")]
    CommandQueued { id: CommandId, kind: String },
    /// For finding mistakes. The hub couldn't use something that a machine reported.
    #[serde(rename = "machine.event_skipped")]
    EventSkipped { seq: u64, kind: String, reason: String },
}

impl Happened for MachineEvent {}
