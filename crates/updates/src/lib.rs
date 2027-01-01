//! Finds new versions of Huxflux, and changes the hub and the machines to them without disturbing agents.

mod commands {
    pub(crate) mod cancel_update;
    pub(crate) mod change_updates;
    pub(crate) mod install_update;
}
mod updates_events;
mod updates_going;
mod updates_http;
mod updates_model;
mod updates_queries;
mod updates_service;
mod updates_store;

pub use commands::{
    cancel_update::cancel_update, change_updates::change_updates, install_update::install_update,
};
pub use updates_events::UpdateEvent;
pub use updates_going::{Updates, Ways};
pub use updates_http::routes;
pub use updates_model::{
    Automatic, Available, ChangeUpdates, InstallUpdate, LastUpdate, MachineVersion, UpdateState, When,
};
pub use updates_queries::state;
pub use updates_service::UpdatesService;

pub const MIGRATIONS: &[huxflux_store::Migration] = &[huxflux_store::Migration {
    feature: "updates",
    version: 1,
    sql: include_str!("../migrations/0001_updates.sql"),
}];
