//! What the log says about this feature, and so what apps and the description of the API get.

use huxflux_store::Happened;
use serde::Serialize;
use utoipa::ToSchema;

use crate::crashes_model::CrashSummary;

/// What happened with reports about crashes.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum CrashEvent {
    /// A part of Huxflux ended unexpectedly, and there is a report.
    #[serde(rename = "crash.reported")]
    Reported(CrashSummary),
    /// The user deleted a report.
    #[serde(rename = "crash.deleted")]
    Deleted {},
}

impl Happened for CrashEvent {}
