//! Puts the features together, serves the API and starts and stops everything.

mod hub_api;
mod hub_artifact_keys;
mod hub_away;
mod hub_code_hosts;
mod hub_crashes;
mod hub_database;
mod hub_deciders;
mod hub_described;
mod hub_events;
mod hub_home;
mod hub_plugin_host;
mod hub_plugin_sandbox;
mod hub_plugin_way;
mod hub_plugins;
mod hub_process;
mod hub_surroundings;
mod hub_tools;
mod hub_upkeep;
mod hub_ways;

pub use hub_api::openapi;
pub use hub_code_hosts::built_in_code_hosts;
pub use hub_crashes::tell_that_the_hub_cannot_start;
pub use hub_database::{copy_database, forget_secrets, go_back_to};
pub use hub_deciders::built_in_deciders;
pub use hub_home::{address_file, local_token_file};
pub use hub_plugin_host::PluginHost;
pub use hub_plugin_sandbox::Supplies;
pub use hub_process::{Hub, Settings};
pub use hub_ways::built_in_ways;
pub use huxflux_files::Limits;
pub use huxflux_updates::{Updates, Ways};
