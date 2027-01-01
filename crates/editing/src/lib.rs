//! People and agents edit an artifact at the same time.

mod editing_connection;
mod editing_desk;
mod editing_http;
mod editing_limits;
mod editing_model;
mod editing_open;
mod editing_rooms;
mod editing_service;
mod editing_store;
mod commands {
    pub(crate) mod change_document;
    pub(crate) mod forget_document;
    pub(crate) mod join_document;
    pub(crate) mod merge_version;
    pub(crate) mod open_document;
    pub(crate) mod restart_document;
    pub(crate) mod save_document;
}

pub use editing_connection::Connection;
pub use editing_desk::{Editing, Person};
pub use editing_http::routes;
pub use editing_model::{Editor, News, Opened, Opening, Seat};
pub use editing_service::EditingService;

pub const MIGRATIONS: &[huxflux_store::Migration] = &[huxflux_store::Migration {
    feature: "editing",
    version: 1,
    sql: include_str!("../migrations/0001_editing.sql"),
}];
