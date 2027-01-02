//! Where an agent may act as the user, in the user's own Chrome.

mod sites_chrome;
mod sites_events;
mod sites_http;
mod sites_model;
mod sites_queries;
mod sites_store;
mod sites_tool;
mod commands {
    pub(crate) mod forget_site;
    pub(crate) mod use_site;
}

pub use commands::{forget_site::forget_site, use_site::use_site};
pub use sites_events::SiteEvent;
pub use sites_http::routes;
pub use sites_model::{AllowedSite, Permit};
pub use sites_queries::allowed_sites;
pub use sites_tool::tools;

pub const MIGRATIONS: &[huxflux_store::Migration] = &[huxflux_store::Migration {
    feature: "sites",
    version: 1,
    sql: include_str!("../migrations/0001_sites.sql"),
}];
