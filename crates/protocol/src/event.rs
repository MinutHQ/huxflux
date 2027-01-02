use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Clients resume from the last `seq` they saw.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Event {
    /// Always increases. Gaps are possible and mean nothing.
    pub seq: u64,
    /// Unix time in milliseconds.
    pub at_ms: i64,
    /// What it is about, such as `agent:agt_…`. Clients filter on this.
    pub topic: String,
    /// What happened, such as `turn.changed`. `KnownEvent` has the types and what each has as `data`. Clients must ignore
    /// types they don't know, because newer hubs have more.
    #[serde(rename = "type")]
    pub kind: String,
    /// Who caused it. Missing when it was the hub itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub actor: Option<String>,
    pub data: serde_json::Value,
}
