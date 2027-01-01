//! Makes the hub reachable from anywhere through a relay that can read nothing.

mod remote_events;
mod commands {
    pub(crate) mod add_key;
    pub(crate) mod create_link;
    pub(crate) mod pair_app;
    pub(crate) mod set_outside;
    pub(crate) mod sign_in;
    pub(crate) mod use_relay;
}
mod remote_connection;
mod remote_ended;
mod remote_http;
mod remote_issuer;
mod remote_machines;
mod remote_model;
mod remote_outside_model;
mod remote_outside_service;
mod remote_outside_store;
mod remote_queries;
mod remote_service;
mod remote_sign_in;
mod remote_store;
mod remote_strangers;
mod remote_told;

pub use commands::{
    add_key::add_key, create_link::create_link, pair_app::pair_app, set_outside::set_outside,
    sign_in::sign_in, use_relay::use_relay,
};
pub use remote_events::RemoteEvent;
pub use remote_http::routes;
pub use remote_model::{Admitted, LastWords, Overview, Relay, Remote, State};
pub use remote_outside_model::{Certificate, Outside, OutsideState};
pub use remote_queries::{client_of, outside, relay, signed_out, way_to_hub};
pub use remote_service::serve;

pub const MIGRATIONS: &[huxflux_store::Migration] = &[
    huxflux_store::Migration {
        feature: "remote",
        version: 1,
        sql: include_str!("../migrations/0001_remote.sql"),
    },
    huxflux_store::Migration {
        feature: "remote",
        version: 2,
        sql: include_str!("../migrations/0002_sign_in.sql"),
    },
    huxflux_store::Migration {
        feature: "remote",
        version: 3,
        sql: include_str!("../migrations/0003_ended.sql"),
    },
    huxflux_store::Migration {
        feature: "remote",
        version: 4,
        sql: include_str!("../migrations/0004_outside.sql"),
    },
    huxflux_store::Migration {
        feature: "remote",
        version: 5,
        sql: include_str!("../migrations/0005_sealed.sql"),
    },
];

/// Deletes what can't be read anymore, for when the key of what is encrypted is lost.
pub const FORGET_SECRETS: &str = include_str!("../migrations/forget_secrets.sql");

/// Every saved secret, one in each row. Texts in JSON count by themselves. For taking them out of a report.
pub const SAVED_SECRETS: &str = include_str!("../migrations/saved_secrets.sql");
