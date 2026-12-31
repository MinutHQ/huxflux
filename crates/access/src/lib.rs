//! Who may connect: pairing codes, the apps that use the API, and agent systems outside Huxflux.

mod access_attempts;
mod access_connections_http;
mod access_connections_model;
mod access_connections_queries;
mod access_connections_store;
mod access_follow;
mod access_http;
mod access_model;
mod access_queries;
mod access_secrets;
mod access_store;
mod commands {
    pub(crate) mod add_client;
    pub(crate) mod add_connection;
    pub(crate) mod change_connection;
    pub(crate) mod create_pairing_code;
    pub(crate) mod pair_client;
    pub(crate) mod remove_client;
    pub(crate) mod remove_connection;
    pub(crate) mod use_pairing_code;
}

pub use access_attempts::Attempts;
pub use access_connections_model::{OutsideAgent, Rights};
pub use access_connections_queries::{authenticate_connection, connection_name, connections, rights};
pub use access_follow::until_removed;
pub use access_http::{bearer, open_routes, require_client, routes};
pub use access_model::{Client, Device, PairingCode};
pub use access_queries::{authenticate_client, clients};
pub use access_secrets::{hash_token, new_token};
pub use commands::{
    add_client::add_client,
    add_connection::add_connection,
    change_connection::{CONNECTION_CHANGED, change_connection},
    create_pairing_code::create_pairing_code,
    pair_client::pair_client,
    remove_client::{CLIENT_REMOVED, remove_client},
    remove_connection::{CONNECTION_REMOVED, remove_connection},
    use_pairing_code::use_pairing_code,
};

pub const MIGRATIONS: &[huxflux_store::Migration] = &[
    huxflux_store::Migration {
        feature: "access",
        version: 1,
        sql: include_str!("../migrations/0001_access.sql"),
    },
    huxflux_store::Migration {
        feature: "access",
        version: 2,
        sql: include_str!("../migrations/0002_connections.sql"),
    },
];
