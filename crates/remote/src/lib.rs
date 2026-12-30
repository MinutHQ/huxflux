//! Makes the hub reachable from anywhere through a relay that can read nothing.

mod commands {
    pub(crate) mod add_key;
    pub(crate) mod create_link;
    pub(crate) mod pair_app;
    pub(crate) mod use_relay;
}
mod remote_connection;
mod remote_http;
mod remote_model;
mod remote_queries;
mod remote_service;
mod remote_store;

pub use commands::{add_key::add_key, create_link::create_link, pair_app::pair_app, use_relay::use_relay};
pub use remote_http::routes;
pub use remote_model::{Overview, Relay, Remote, State};
pub use remote_queries::{client_of, relay};
pub use remote_service::serve;

pub const MIGRATIONS: &[huxflux_store::Migration] = &[huxflux_store::Migration {
    feature: "remote",
    version: 1,
    sql: include_str!("../migrations/0001_remote.sql"),
}];
