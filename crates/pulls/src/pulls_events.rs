//! What the log says about this feature, and so what apps and the description of the API get.

use huxflux_kernel::AgentId;
use huxflux_store::Happened;
use serde::Serialize;
use utoipa::ToSchema;

use crate::{
    pulls_model::{Pull, Trouble},
    pulls_news::PullNews,
};

/// What happened with pull requests.
#[derive(Clone, Debug, Serialize, ToSchema)]
#[serde(tag = "type", content = "data")]
pub enum PullEvent {
    /// A pull request has changed.
    #[serde(rename = "pull.changed")]
    Changed(Box<Pull>),
    /// It was read again and is still the same.
    #[serde(rename = "pull.read")]
    Read { read_at_ms: i64 },
    /// Someone wants its newest state, which comes with `pull.changed` or `pull.read`.
    #[serde(rename = "pull.asked")]
    Asked {},
    /// It belongs to this agent's work.
    #[serde(rename = "pull.linked")]
    Linked { agent: AgentId },
    /// It no longer belongs to this agent's work.
    #[serde(rename = "pull.unlinked")]
    Unlinked { agent: AgentId },
    /// Which news agents get by themselves.
    #[serde(rename = "pull_news.changed")]
    NewsChanged(PullNews),
    /// The hub can't read from this service as usual, or can again.
    #[serde(rename = "code_host.changed")]
    HostChanged {
        problem: Option<Trouble>,
        waits_until_ms: Option<i64>,
        /// The user asked for a check, and the host hasn't answered yet.
        is_checking: bool,
    },
}

impl Happened for PullEvent {}
