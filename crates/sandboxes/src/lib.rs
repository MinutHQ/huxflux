//! Machines that the hub makes for agents, with only what the user puts into them. How is up to each `SandboxKind`.

mod commands {
    pub(crate) mod create_sandbox;
    pub(crate) mod remove_sandbox;
    pub(crate) mod run_sandbox;
}
mod sandboxes_http;
mod sandboxes_kind;
mod sandboxes_leave;
mod sandboxes_model;
mod sandboxes_queries;
mod sandboxes_service;
mod sandboxes_settle;
mod sandboxes_steps;
mod sandboxes_store;

pub use commands::{
    create_sandbox::create_sandbox, remove_sandbox::remove_sandbox, run_sandbox::run_sandbox,
};
pub use sandboxes_http::routes;
pub use sandboxes_kind::{Abilities, Blueprint, Door, Found, Kinds, SandboxKind, Surroundings, WayHome};
pub use sandboxes_model::{KindInfo, NewSandbox, Overview, Sandbox, Stage};
pub use sandboxes_queries::{check_fits, is_sandbox, sandboxes};
pub use sandboxes_service::SandboxesService;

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
];
