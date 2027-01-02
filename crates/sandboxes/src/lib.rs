//! Machines that the hub makes for agents, with only what the user puts into them. How is up to each `SandboxKind`.

mod sandboxes_events;
mod commands {
    pub(crate) mod create_sandbox;
    pub(crate) mod decide_unknown;
    pub(crate) mod remove_sandbox;
    pub(crate) mod run_sandbox;
    pub(crate) mod set_pause;
    pub(crate) mod set_saving;
    pub(crate) mod wake_sandbox;
}
mod sandboxes_abilities;
mod sandboxes_http;
mod sandboxes_kind;
mod sandboxes_leave;
mod sandboxes_model;
mod sandboxes_queries;
mod sandboxes_report;
mod sandboxes_rest;
mod sandboxes_saving;
mod sandboxes_service;
mod sandboxes_settle;
mod sandboxes_steps;
mod sandboxes_store;
mod sandboxes_unknown;
mod sandboxes_unknown_store;

pub use commands::{
    create_sandbox::create_sandbox,
    decide_unknown::keep_unknown,
    remove_sandbox::remove_sandbox,
    run_sandbox::run_sandbox,
    set_pause::set_pause,
    set_saving::{set_saving, set_saving_for_all},
    wake_sandbox::{note_user, wake_sandbox},
};
pub use sandboxes_events::SandboxEvent;
pub use sandboxes_http::routes;
pub use sandboxes_kind::{
    Abilities, Blueprint, Door, FILES_LOST, Found, Kinds, SandboxKind, Surroundings, WayHome,
};
pub use sandboxes_model::{Fate, KindInfo, NewSandbox, Overview, Sandbox, Stage, Unknown};
pub use sandboxes_queries::{
    admitted_machines, check_credential, check_fits, hides_credentials, is_sandbox, reach_on, sandboxes,
    unknown_sandboxes,
};
pub use sandboxes_saving::{Saving, SavingChoice, saving};
pub use sandboxes_service::SandboxesService;

/// Of all events about sandboxes.
pub const TOPIC: &str = "sandboxes";

pub const MIGRATIONS: &[huxflux_store::Migration] = &[
    huxflux_store::Migration {
        feature: "sandboxes",
        version: 1,
        sql: include_str!("../migrations/0001_sandboxes.sql"),
    },
    huxflux_store::Migration {
        feature: "sandboxes",
        version: 2,
        sql: include_str!("../migrations/0002_lifetime.sql"),
    },
    huxflux_store::Migration {
        feature: "sandboxes",
        version: 3,
        sql: include_str!("../migrations/0003_unsaved.sql"),
    },
    huxflux_store::Migration {
        feature: "sandboxes",
        version: 4,
        sql: include_str!("../migrations/0004_unknown.sql"),
    },
    huxflux_store::Migration {
        feature: "sandboxes",
        version: 5,
        sql: include_str!("../migrations/0005_pause.sql"),
    },
    huxflux_store::Migration {
        feature: "sandboxes",
        version: 6,
        sql: include_str!("../migrations/0006_saving.sql"),
    },
    huxflux_store::Migration {
        feature: "sandboxes",
        version: 7,
        sql: include_str!("../migrations/0007_access.sql"),
    },
];
