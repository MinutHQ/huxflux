//! Reports about parts of Huxflux that ended unexpectedly, on the hub's computer and on other machines.

mod commands {
    pub(crate) mod delete_crash;
    pub(crate) mod save_crash;
}
mod crashes_events;
mod crashes_http;
mod crashes_model;
mod crashes_queries;
mod crashes_reactions;
mod crashes_service;
mod crashes_store;

pub use commands::{delete_crash::delete_crash, save_crash::save_crash};
pub use crashes_events::CrashEvent;
pub use crashes_http::routes;
pub use crashes_model::{Crash, CrashSummary, Here, Secrets, Series};
pub use crashes_queries::{crash, crashes, worth_telling};
pub use crashes_reactions::CrashesListener;
pub use crashes_service::CrashesService;

pub const MIGRATIONS: &[huxflux_store::Migration] = &[huxflux_store::Migration {
    feature: "crashes",
    version: 1,
    sql: include_str!("../migrations/0001_crashes.sql"),
}];
