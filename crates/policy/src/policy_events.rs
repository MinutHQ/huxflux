//! What the log says about this feature, and so what apps and the description of the API get.

use huxflux_kernel::{GrantId, RequestId};
use huxflux_store::Happened;
use serde::Serialize;
use utoipa::ToSchema;

use crate::{
    policy_levels::{Action, Level},
    policy_model::{Answer, Grant, Request},
};

/// What happened with permissions.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum PolicyEvent {
    /// An agent needs the user's permission.
    #[serde(rename = "approval.requested")]
    ApprovalRequested(Request),
    /// The user has decided.
    #[serde(rename = "approval.answered")]
    ApprovalAnswered { id: RequestId, answer: Answer },
    /// The agent has used this permission, so it is over.
    #[serde(rename = "approval.closed")]
    ApprovalClosed { id: RequestId },
    /// An agent noted that the user told it to do something.
    #[serde(rename = "grant.recorded")]
    GrantRecorded(Grant),
    /// This no longer counts.
    #[serde(rename = "grant.revoked")]
    GrantRevoked { id: GrantId, action: Action },
    /// What agents may do. The scope is `default` or the ID of a project or an agent.
    #[serde(rename = "policy.changed")]
    PolicyChanged { scope: String, action: Action, level: Option<Level> },
}

impl Happened for PolicyEvent {}
