//! What agents use: tokens, cost, and the usage limits of accounts. Only what harnesses report, never a guess.

mod usage_events;
mod usage_http;
mod usage_limits;
mod usage_limits_store;
mod usage_model;
mod usage_queries;
mod usage_reactions;
mod usage_recent;
mod usage_store;

pub use usage_events::UsageEvent;
pub use usage_http::routes;
pub use usage_limits::AccountLimits;
pub use usage_model::{AgentSum, AgentUsage, Day, HarnessSum, Period, ProjectUsage, Sum, TurnUsage};
pub use usage_queries::{of_agent, of_project, of_turns, period, recent_usage, usage_limits};
pub use usage_reactions::UsageListener;
pub use usage_recent::{AccountRecent, HarnessRecent, Recent, RecentSum, RecentUsage};

pub const MIGRATIONS: &[huxflux_store::Migration] = &[
    huxflux_store::Migration {
        feature: "usage",
        version: 1,
        sql: include_str!("../migrations/0001_usage.sql"),
    },
    huxflux_store::Migration {
        feature: "usage",
        version: 2,
        sql: include_str!("../migrations/0002_accounts.sql"),
    },
];
