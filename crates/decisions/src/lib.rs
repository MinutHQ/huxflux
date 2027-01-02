//! Small decisions between fixed options, made by a model that the user chose. Without one, nothing is asked.

mod decisions_events;
mod commands {
    pub(crate) mod connect_decider;
    pub(crate) mod disconnect_decider;
}
mod decisions_asking;
mod decisions_decider;
mod decisions_http;
mod decisions_model;
mod decisions_store;

pub use commands::{connect_decider::connect_decider, disconnect_decider::disconnect_decider};
pub use decisions_asking::{ask, overview};
pub use decisions_decider::{Access, Answer, Decider, DeciderInfo, Deciders};
pub use decisions_events::DeciderEvent;
pub use decisions_http::routes;
pub use decisions_model::{Choice, Connection, NewConnection, Overview, Question, Verdict};

pub const MIGRATIONS: &[huxflux_store::Migration] = &[huxflux_store::Migration {
    feature: "decisions",
    version: 1,
    sql: include_str!("../migrations/0001_decisions.sql"),
}];
