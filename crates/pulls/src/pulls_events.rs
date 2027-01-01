//! What the log says about this feature, and so what apps and the description of the API get.

use huxflux_kernel::AgentId;
use huxflux_store::Happened;
use serde::Serialize;
use utoipa::ToSchema;

use crate::pulls_model::{Pull, Trouble};

/// What happened with pull requests.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum PullEvent {
    /// A pull request has changed.
    #[serde(rename = "pull.changed")]
    Changed(Box<Pull>),
    /// Someone wants its newest state, which comes with `pull.changed`.
    #[serde(rename = "pull.asked")]
    Asked {},
    /// It belongs to this agent's work.
    #[serde(rename = "pull.linked")]
    Linked { agent: AgentId },
    /// It no longer belongs to this agent's work.
    #[serde(rename = "pull.unlinked")]
    Unlinked { agent: AgentId },
    /// The hub can't read from this service as usual, or can again.
    #[serde(rename = "code_host.changed")]
    HostChanged { problem: Option<Trouble>, waits_until_ms: Option<i64> },
}

impl Happened for PullEvent {}
