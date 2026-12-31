//! Puts the features together, serves the API and starts and stops everything.

mod hub_api;
mod hub_code_hosts;
mod hub_deciders;
mod hub_events;
mod hub_home;
mod hub_plugin_host;
mod hub_plugin_sandbox;
mod hub_plugin_way;
mod hub_plugins;
mod hub_process;
mod hub_surroundings;
mod hub_upkeep;
mod hub_ways;

/// What the hub cleans up after features that are gone.
pub(crate) const MIGRATIONS: &[huxflux_store::Migration] = &[huxflux_store::Migration {
    feature: "hub",
    version: 1,
    sql: include_str!("../migrations/0001_no_trackers.sql"),
}];

pub use hub_api::openapi;
pub use hub_code_hosts::built_in_code_hosts;
pub use hub_deciders::built_in_deciders;
pub use hub_home::local_token_file;
pub use hub_plugin_host::PluginHost;
pub use hub_plugin_sandbox::Supplies;
pub use hub_process::{Hub, Settings};
pub use hub_ways::built_in_ways;
pub use huxflux_files::Limits;
