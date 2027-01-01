//! Who may connect: pairing codes, the apps that use the API, and agent systems outside Huxflux.

mod access_artifact_keys_http;
mod access_artifact_keys_model;
mod access_artifact_keys_queries;
mod access_artifact_keys_store;
mod access_attempts;
mod access_connections_http;
mod access_connections_model;
mod access_connections_queries;
mod access_connections_store;
mod access_events;
mod access_follow;
mod access_http;
mod access_model;
mod access_mutes_http;
mod access_mutes_queries;
mod access_mutes_store;
mod access_queries;
mod access_secrets;
mod access_store;
mod commands {
    pub(crate) mod add_artifact_key;
    pub(crate) mod add_client;
    pub(crate) mod add_connection;
    pub(crate) mod change_artifact_key;
    pub(crate) mod change_connection;
    pub(crate) mod create_pairing_code;
    pub(crate) mod mute_connection;
    pub(crate) mod pair_client;
    pub(crate) mod remove_artifact_key;
    pub(crate) mod remove_client;
    pub(crate) mod remove_connection;
    pub(crate) mod use_pairing_code;
}

pub use access_artifact_keys_model::{ArtifactKey, KeyContent, KeyReach};
pub use access_artifact_keys_queries::{artifact_key, artifact_keys, is_artifact_key, use_artifact_key};
pub use access_attempts::Attempts;
pub use access_connections_http::KeepPicture;
pub use access_connections_model::{OutsideAgent, Rights};
pub use access_connections_queries::{
    authenticate_connection, bot_author, connection_name, connections, rights,
};
pub use access_events::AccessEvent;
pub use access_follow::{until_key_removed, until_removed};
pub use access_http::{bearer, open_routes, require_client, routes};
pub use access_model::{Client, Device, PairingCode};
pub use access_mutes_queries::{check_not_muted, is_muted};
pub use access_queries::{authenticate_client, clients};
pub use access_secrets::{hash_token, new_token};
pub use commands::{
    add_artifact_key::add_artifact_key,
    add_client::add_client,
    add_connection::add_connection,
    change_artifact_key::change_artifact_key,
    change_connection::{CONNECTION_CHANGED, change_connection},
    create_pairing_code::create_pairing_code,
    mute_connection::mute_connection,
    pair_client::pair_client,
    remove_artifact_key::remove_artifact_key,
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
    huxflux_store::Migration {
        feature: "access",
        version: 3,
        sql: include_str!("../migrations/0003_artifact_keys.sql"),
    },
    huxflux_store::Migration {
        feature: "access",
        version: 4,
        sql: include_str!("../migrations/0004_access.sql"),
    },
    huxflux_store::Migration {
        feature: "access",
        version: 5,
        sql: include_str!("../migrations/0005_bots.sql"),
    },
    huxflux_store::Migration {
        feature: "access",
        version: 6,
        sql: include_str!("../migrations/0006_pictures.sql"),
    },
];
