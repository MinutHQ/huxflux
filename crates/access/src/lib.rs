//! Who may connect: pairing codes, the apps that use the API, and agent systems outside Huxflux.

mod access_artifact_keys_http;
mod access_artifact_keys_model;
mod access_artifact_keys_queries;
mod access_artifact_keys_store;
mod access_attempts;
mod access_bots_http;
mod access_bots_model;
mod access_bots_queries;
mod access_bots_store;
mod access_connections_http;
mod access_connections_model;
mod access_connections_queries;
mod access_connections_store;
mod access_events;
mod access_follow;
mod access_http;
mod access_model;
mod access_queries;
mod access_secrets;
mod access_store;
mod commands {
    pub(crate) mod add_artifact_key;
    pub(crate) mod add_bot;
    pub(crate) mod add_client;
    pub(crate) mod add_connection;
    pub(crate) mod add_link;
    pub(crate) mod change_artifact_key;
    pub(crate) mod change_connection;
    pub(crate) mod change_writers;
    pub(crate) mod create_pairing_code;
    pub(crate) mod drop_unlisted;
    pub(crate) mod mute_connection;
    pub(crate) mod pair_client;
    pub(crate) mod remove_artifact_key;
    pub(crate) mod remove_client;
    pub(crate) mod remove_connection;
    pub(crate) mod remove_link;
    pub(crate) mod use_pairing_code;
}

pub use access_artifact_keys_model::{ArtifactKey, KeyContent, KeyReach};
pub use access_artifact_keys_queries::{artifact_key, artifact_keys, is_artifact_key, use_artifact_key};
pub use access_attempts::Attempts;
pub use access_bots_model::{Bot, Link, NewBot, Person, Writers};
pub use access_bots_queries::{
    bot_author, bots_of, check_not_muted, is_linked, is_muted, link, links, writer,
};
pub use access_connections_model::{OutsideAgent, Rights};
pub use access_connections_queries::{authenticate_connection, connection_name, connections, rights};
pub use access_events::AccessEvent;
pub use access_follow::{until_key_removed, until_removed};
pub use access_http::{bearer, open_routes, require_client, routes};
pub use access_model::{Client, Device, PairingCode};
pub use access_queries::{authenticate_client, clients};
pub use access_secrets::{hash_token, new_token};
pub use commands::{
    add_artifact_key::add_artifact_key,
    add_bot::add_bot,
    add_client::add_client,
    add_connection::add_connection,
    add_link::add_link,
    change_artifact_key::change_artifact_key,
    change_connection::{CONNECTION_CHANGED, change_connection},
    change_writers::change_writers,
    create_pairing_code::create_pairing_code,
    drop_unlisted::drop_unlisted,
    mute_connection::mute_connection,
    pair_client::pair_client,
    remove_artifact_key::remove_artifact_key,
    remove_client::{CLIENT_REMOVED, remove_client},
    remove_connection::{CONNECTION_REMOVED, remove_connection},
    remove_link::{LINK_REMOVED, remove_link},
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
];
