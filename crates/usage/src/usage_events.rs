//! What the log says about this feature, and so what apps and the description of the API get.

use huxflux_kernel::{Account, TurnId};
use huxflux_protocol::Cost;
use huxflux_store::Happened;
use serde::Serialize;
use utoipa::ToSchema;

/// What happened with costs and limits.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum UsageEvent {
    /// A turn cost this much more.
    #[serde(rename = "usage.cost_added")]
    CostAdded { turn: TurnId, cost: Cost },
    /// How much of the user's plan is left. Load it again if you show it.
    #[serde(rename = "usage.limits_changed")]
    LimitsChanged { harness: String, account: Account },
}

impl Happened for UsageEvent {}
