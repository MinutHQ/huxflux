//! What the log says about this feature, and so what apps and the description of the API get.

use huxflux_kernel::SandboxId;
use huxflux_store::Happened;
use serde::Serialize;
use utoipa::ToSchema;

use crate::{
    sandboxes_model::{Sandbox, Unknown},
    sandboxes_saving::Saving,
};

/// What happened with sandboxes.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum SandboxEvent {
    /// There is a new sandbox.
    #[serde(rename = "sandbox.created")]
    Created(Sandbox),
    /// The user changed how long it runs.
    #[serde(rename = "sandbox.changed")]
    Changed(Sandbox),
    /// It is in another state than before.
    #[serde(rename = "sandbox.checked")]
    Checked(Sandbox),
    /// It stops soon.
    #[serde(rename = "sandbox.ending")]
    Ending(Sandbox),
    /// Its time is over.
    #[serde(rename = "sandbox.ended")]
    Ended(Sandbox),
    /// It sleeps, and keeps its files.
    #[serde(rename = "sandbox.paused")]
    Paused(Sandbox),
    /// It starts again.
    #[serde(rename = "sandbox.waking")]
    Waking(Sandbox),
    /// It runs again.
    #[serde(rename = "sandbox.awake")]
    Awake(Sandbox),
    /// Its work is saved, and then it is deleted.
    #[serde(rename = "sandbox.leaving")]
    Leaving(Sandbox),
    /// It is being deleted.
    #[serde(rename = "sandbox.removing")]
    Removing(Sandbox),
    /// It is gone.
    #[serde(rename = "sandbox.removed")]
    Removed { id: SandboxId },
    /// The service lists a sandbox that this hub doesn't know.
    #[serde(rename = "sandbox.unknown")]
    Unknown(Unknown),
    /// The user wants such a sandbox deleted.
    #[serde(rename = "sandbox.unwanted")]
    Unwanted(Unknown),
    /// What happens to unfinished work in sandboxes.
    #[serde(rename = "sandboxes.saving_changed")]
    SavingChanged(Saving),
}

impl Happened for SandboxEvent {}
