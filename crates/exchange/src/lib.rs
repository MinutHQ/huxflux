//! Exchanging artifacts with other systems over an open protocol. This hub is the home of its own artifacts there,
//! and a client for artifacts whose home is elsewhere.

mod exchange_events;
mod commands {
    pub(crate) mod disconnect_server;
    pub(crate) mod finish_push;
    pub(crate) mod keep_version;
    pub(crate) mod lose_home;
    pub(crate) mod plan_push;
    pub(crate) mod save_server;
}
mod exchange_credentials;
mod exchange_data_tool;
mod exchange_files;
mod exchange_home_comments_http;
mod exchange_home_data_http;
mod exchange_home_http;
mod exchange_home_visitor;
mod exchange_homes;
mod exchange_http;
mod exchange_model;
mod exchange_network;
mod exchange_news;
mod exchange_oauth;
mod exchange_pace;
mod exchange_page_http;
mod exchange_pushes_model;
mod exchange_pushes_store;
mod exchange_records;
mod exchange_refused;
mod exchange_remote;
mod exchange_sending;
mod exchange_servers;
mod exchange_service;
mod exchange_spaces;
mod exchange_store;
mod exchange_there_http;
mod exchange_tools;
mod exchange_trouble;

pub use exchange_events::ExchangeEvent;
pub use exchange_home_http::{API, home_routes};
pub use exchange_http::{ask_home_first, routes};
pub use exchange_model::Server;
pub use exchange_servers::Exchange;
pub use exchange_service::ExchangeService;
pub use exchange_tools::{tools, with_homes};

pub const MIGRATIONS: &[huxflux_store::Migration] = &[huxflux_store::Migration {
    feature: "exchange",
    version: 1,
    sql: include_str!("../migrations/0001_servers.sql"),
}];

/// Deletes what can't be read anymore, for when the key of what is encrypted is lost.
pub const FORGET_SECRETS: &str = include_str!("../migrations/forget_secrets.sql");

/// Every saved secret, one in each row. Texts in JSON count by themselves. For taking them out of a report.
pub const SAVED_SECRETS: &str = include_str!("../migrations/saved_secrets.sql");
