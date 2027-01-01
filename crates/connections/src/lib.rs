//! Work that agent systems outside Huxflux ask for, over standard protocols.

mod connections_told;
mod commands {
    pub(crate) mod add_callback;
    pub(crate) mod add_words;
    pub(crate) mod answer;
    pub(crate) mod ask;
    pub(crate) mod refresh;
    pub(crate) mod remove_callback;
    pub(crate) mod reply;
    pub(crate) mod stop_request;
    pub(crate) mod subscribe;
    pub(crate) mod unsubscribe;
}
mod connections_a2a_callbacks;
mod connections_a2a_card;
mod connections_a2a_error;
mod connections_a2a_http;
mod connections_a2a_model;
mod connections_a2a_results;
mod connections_a2a_stream;
mod connections_callbacks_calls;
mod connections_callbacks_model;
mod connections_callbacks_service;
mod connections_callbacks_store;
mod connections_connect_service;
mod connections_events;
mod connections_follow;
mod connections_happenings;
mod connections_http;
mod connections_mcp_events;
mod connections_mcp_events_stream;
mod connections_mcp_http;
mod connections_mcp_listen;
mod connections_mcp_resources;
mod connections_mcp_tasks;
mod connections_mcp_tools;
mod connections_mcp_webhooks;
mod connections_model;
mod connections_oauth_http;
mod connections_oauth_model;
mod connections_oauth_page;
mod connections_outbound;
mod connections_places;
mod connections_pulls_model;
mod connections_pulls_store;
mod connections_queries;
mod connections_results;
mod connections_service;
mod connections_store;
mod connections_tell;
mod connections_webhooks_calls;
mod connections_webhooks_model;
mod connections_webhooks_store;

pub use commands::{
    add_callback::add_callback,
    add_words::add_words,
    answer::answer,
    ask::ask,
    refresh::{REQUEST_CHANGED, refresh},
    remove_callback::remove_callback,
    reply::{Said, reply},
    stop_request::stop_request,
    subscribe::{Subscribed, subscribe},
    unsubscribe::unsubscribe,
};
pub use connections_callbacks_model::{Callback, NewCallback, Proof};
pub use connections_callbacks_service::CallbacksService;
pub use connections_connect_service::ConnectService;
pub use connections_http::routes;
pub use connections_model::{Kind, NewRequest, Progress, Question, Request, State, Told};
pub use connections_outbound::{Names, Outbound};
pub use connections_queries::progress;
pub use connections_service::ConnectionsService;
pub use connections_told::ConnectionEvent;
pub use connections_webhooks_model::{Delivery, Lifetime, NewWebhook, Secret};

pub const MIGRATIONS: &[huxflux_store::Migration] = &[
    huxflux_store::Migration {
        feature: "connections",
        version: 1,
        sql: include_str!("../migrations/0001_requests.sql"),
    },
    huxflux_store::Migration {
        feature: "connections",
        version: 2,
        sql: include_str!("../migrations/0002_callbacks.sql"),
    },
    huxflux_store::Migration {
        feature: "connections",
        version: 3,
        sql: include_str!("../migrations/0003_sealed.sql"),
    },
    huxflux_store::Migration {
        feature: "connections",
        version: 4,
        sql: include_str!("../migrations/0004_webhooks.sql"),
    },
    huxflux_store::Migration {
        feature: "connections",
        version: 5,
        sql: include_str!("../migrations/0005_pulls.sql"),
    },
];

/// Deletes what can't be read anymore, for when the key of what is encrypted is lost.
pub const FORGET_SECRETS: &str = include_str!("../migrations/forget_secrets.sql");

/// Every saved secret, one in each row. Texts in JSON count by themselves. For taking them out of a report.
pub const SAVED_SECRETS: &str = include_str!("../migrations/saved_secrets.sql");
