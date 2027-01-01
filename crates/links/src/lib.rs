//! Other agent systems that the user has linked by signing in once, and the way to their bots. `SPEC.md` describes
//! what such a system has to do.

mod commands {
    pub(crate) mod add_bots;
    pub(crate) mod agree;
    pub(crate) mod end_link;
}
mod links_a2a;
mod links_bots;
mod links_calls;
mod links_desk;
mod links_events;
mod links_extension;
mod links_http;
mod links_model;
mod links_protocol;
mod links_queries;
mod links_service;
mod links_store;
mod links_there;
mod links_upkeep;

pub use commands::{add_bots::add_bots, agree::agree, end_link::end_link};
pub use links_desk::{Links, Reached};
pub use links_events::LinksEvent;
pub use links_extension::{EXTENSION, EXTENSION_HEADER, Signed};
pub use links_http::routes;
pub use links_model::{BotChoice, LinkProposal, LinkState, Linked, OfferedBot, Pictures, Ready};
pub use links_protocol::Found;
pub use links_queries::link_of;
pub use links_service::LinksService;

pub const MIGRATIONS: &[huxflux_store::Migration] = &[huxflux_store::Migration {
    feature: "links",
    version: 1,
    sql: include_str!("../migrations/0001_links.sql"),
}];

/// Deletes what can't be read anymore, for when the key of what is encrypted is lost.
pub const FORGET_SECRETS: &str = include_str!("../migrations/forget_secrets.sql");
