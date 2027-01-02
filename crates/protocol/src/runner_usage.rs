//! What harnesses say about tokens, cost and usage limits. What one doesn't say is missing, never zero or a guess.

use huxflux_kernel::{Account, TurnId};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Tokens that the turn used since the last one of these. It can come after the turn has ended.
pub const TURN_TOKENS: &str = "turn.tokens";
/// How long the harness's conversation is. Sent before the turn ends.
pub const TURN_CONTEXT: &str = "turn.context";
/// What the harness's conversation has cost so far.
pub const TURN_COST: &str = "turn.cost";
/// The usage limits of the account that a harness is signed in to. Each one replaces the last.
pub const HARNESS_LIMITS: &str = "harness.limits";

/// Content of `turn.tokens`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnTokens {
    pub turn: TurnId,
    #[serde(flatten)]
    pub used: TokenUse,
}

/// The parts don't overlap. If they are less than `total`, the harness didn't say what the rest was.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct TokenUse {
    pub total: u64,
    /// What the model read in full, besides `cache_written`.
    pub input: Option<u64>,
    pub cache_read: Option<u64>,
    pub cache_written: Option<u64>,
    /// With what the model thought.
    pub output: Option<u64>,
}

impl TokenUse {
    /// From a harness that says no more than this.
    pub fn of(total: u64, cache_read: Option<u64>) -> Self {
        Self { total, cache_read, ..Self::default() }
    }

    /// Without those from the cache, which cost little.
    pub fn new_tokens(&self) -> u64 {
        self.total.saturating_sub(self.cache_read.unwrap_or(0))
    }
}

/// Content of `turn.context`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnContext {
    pub turn: TurnId,
    pub tokens: u64,
    /// The most that the model can hold.
    #[serde(default)]
    pub size: Option<u64>,
}

/// Content of `turn.cost`. Harnesses only know the sum of a conversation, so the hub works out what is new.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TurnCost {
    pub turn: TurnId,
    /// The harness's own conversation.
    pub session: String,
    /// It began in this program. Otherwise the sum may have costs from before that nobody noted.
    pub from_start: bool,
    #[serde(flatten)]
    pub sum: Cost,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct Cost {
    /// As the harness says it, such as `USD`.
    pub currency: String,
    /// Millionths of it.
    pub micros: u64,
}

/// Content of `harness.limits`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HarnessLimits {
    pub harness: String,
    #[serde(default)]
    pub account: Account,
    pub pools: Vec<LimitPool>,
}

/// Something that is used up, such as a plan, the part of a plan for one model, or credits.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct LimitPool {
    pub id: String,
    pub label: Option<String>,
    pub description: Option<String>,
    /// Where the user can see or change it.
    pub url: Option<String>,
    /// `available`, `exhausted` or `unavailable`.
    pub state: Option<String>,
    pub meters: Vec<Meter>,
}

/// One limit of a pool, such as that of a week.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, ToSchema)]
pub struct Meter {
    pub id: String,
    pub label: Option<String>,
    pub used_percent: Option<f64>,
    pub used: Option<f64>,
    pub limit: Option<f64>,
    pub remaining: Option<f64>,
    /// Of `used`, `limit` and `remaining`.
    pub unit: Option<String>,
    /// How long it counts, as an ISO 8601 duration.
    pub window: Option<String>,
    pub resets_at_ms: Option<i64>,
    /// `ok`, `warning` or `exceeded`.
    pub status: Option<String>,
}
