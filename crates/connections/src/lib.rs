//! Work that agent systems outside Huxflux ask for, over standard protocols.

mod commands {
    pub(crate) mod add_words;
    pub(crate) mod answer;
    pub(crate) mod ask;
    pub(crate) mod refresh;
    pub(crate) mod stop_request;
}
mod connections_follow;
mod connections_http;
mod connections_mcp_events;
mod connections_mcp_http;
mod connections_mcp_resources;
mod connections_mcp_tasks;
mod connections_mcp_tools;
mod connections_model;
mod connections_places;
mod connections_queries;
mod connections_results;
mod connections_service;
mod connections_store;

pub use commands::{
    add_words::add_words,
    answer::answer,
    ask::ask,
    refresh::{REQUEST_CHANGED, refresh},
    stop_request::stop_request,
};
pub use connections_http::routes;
pub use connections_model::{Kind, NewRequest, Progress, Question, Request, State, Told};
pub use connections_queries::progress;
pub use connections_service::ConnectionsService;

pub const MIGRATIONS: &[huxflux_store::Migration] = &[huxflux_store::Migration {
    feature: "connections",
    version: 1,
    sql: include_str!("../migrations/0001_requests.sql"),
}];
