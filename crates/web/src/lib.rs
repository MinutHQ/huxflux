//! What every HTTP endpoint shares: errors, reads, and commands that can be repeated safely.

mod web_command;
mod web_error;
mod web_input;
mod web_state;

pub use web_command::{Body, Command, Private, Sender, forget_replies};
pub use web_error::{Failed, Problem, ProblemDetails};
pub use web_input::{Id, Query};
pub use web_state::{Binary, Created, Reply, Snapshot, Web};

pub const MIGRATIONS: &[huxflux_store::Migration] = &[
    huxflux_store::Migration { feature: "web", version: 1, sql: include_str!("../migrations/0001_web.sql") },
    huxflux_store::Migration {
        feature: "web",
        version: 2,
        sql: include_str!("../migrations/0002_marks.sql"),
    },
];

/// Deletes what can't be read anymore, for when the key of what is encrypted is lost.
pub const FORGET_SECRETS: &str = include_str!("../migrations/forget_secrets.sql");
