//! Installs plugins and runs them as programs of their own, which talk to the hub over their input and output.

mod plugins_events;
mod commands {
    pub(crate) mod add_plugin;
    pub(crate) mod approve_plugin;
    pub(crate) mod change_plugin;
    pub(crate) mod decline_plugin;
    pub(crate) mod remove_plugin;
    pub(crate) mod report_run;
}
mod plugins_check;
mod plugins_code_host;
mod plugins_connection;
mod plugins_crashes;
mod plugins_http;
mod plugins_id;
mod plugins_manifest;
mod plugins_model;
mod plugins_package;
mod plugins_process;
mod plugins_queries;
mod plugins_reactions;
mod plugins_running;
mod plugins_store;

pub use commands::{
    add_plugin::add_plugin, approve_plugin::approve_plugin, change_plugin::change_plugin,
    decline_plugin::decline_plugin, remove_plugin::remove_plugin,
};
pub use plugins_check::{Check, check_plugin};
pub use plugins_code_host::{CodeHostEntry, HostAddress};
pub use plugins_connection::Fault;
pub use plugins_events::PluginEvent;
pub use plugins_http::routes;
pub use plugins_id::PluginId;
pub use plugins_manifest::{Manifest, Notifications, PROTOCOL, Permissions, SandboxesEntry, Server};
pub use plugins_model::{AddPlugin, Approval, Plugin, PluginAbout, PluginChange, PluginCopy, PluginTool};
pub use plugins_process::{Limited, Limits, NoLimits, Start, Timing};
pub use plugins_queries::{plugin, plugins, plugins_on, turned_off};
pub use plugins_reactions::TOPIC;
pub use plugins_running::{Copied, PluginFailure, Plugins, PluginsService};

pub const MIGRATIONS: &[huxflux_store::Migration] = &[
    huxflux_store::Migration {
        feature: "plugins",
        version: 1,
        sql: include_str!("../migrations/0001_plugins.sql"),
    },
    huxflux_store::Migration {
        feature: "plugins",
        version: 2,
        sql: include_str!("../migrations/0002_code_host.sql"),
    },
    huxflux_store::Migration {
        feature: "plugins",
        version: 3,
        sql: include_str!("../migrations/0003_sealed.sql"),
    },
];

/// Deletes what can't be read anymore, for when the key of what is encrypted is lost.
pub const FORGET_SECRETS: &str = include_str!("../migrations/forget_secrets.sql");

/// Every saved secret, one in each row. Texts in JSON count by themselves. For taking them out of a report.
pub const SAVED_SECRETS: &str = include_str!("../migrations/saved_secrets.sql");
