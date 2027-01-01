//! Moves what matters from the earlier version of Huxflux to this hub. It only reads the earlier one's data.

mod importer_events;
mod commands {
    pub(crate) mod start_import;
}
mod importer_copy;
mod importer_earlier_store;
mod importer_folder;
mod importer_http;
mod importer_model;
mod importer_plan;
mod importer_preview;
mod importer_queries;
mod importer_running;
mod importer_service;
mod importer_steps;
mod importer_store;
mod importer_talk;
mod importer_tasks;

pub use commands::start_import::start_import;
pub use importer_events::ImportEvent;
pub use importer_http::{Copies, routes};
pub use importer_model::{Counts, Import, ImportState, Kind, LeftOut, NewImport, Odd, Preview};
pub use importer_preview::preview;
pub use importer_queries::import;
pub use importer_running::Ports;
pub use importer_service::ImporterService;

pub const MIGRATIONS: &[huxflux_store::Migration] = &[huxflux_store::Migration {
    feature: "importer",
    version: 1,
    sql: include_str!("../migrations/0001_importer.sql"),
}];
