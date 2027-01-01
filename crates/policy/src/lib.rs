//! What agents may do: levels, grants from conversation and questions to the user.

mod policy_events;
mod commands {
    pub(crate) mod answer_request;
    pub(crate) mod apply_preset;
    pub(crate) mod authorize;
    pub(crate) mod copy_levels;
    pub(crate) mod record_grant;
    pub(crate) mod revoke_grant;
    pub(crate) mod set_level;
}
mod policy_http;
mod policy_levels;
mod policy_model;
mod policy_queries;
mod policy_store;

pub use commands::{
    answer_request::answer_request, apply_preset::apply_preset, authorize::authorize,
    copy_levels::copy_levels, record_grant::record_grant, revoke_grant::revoke_grant, set_level::set_level,
};
pub use policy_events::PolicyEvent;
pub use policy_http::routes;
pub use policy_levels::{Action, Level, Preset, Scope};
pub use policy_model::{
    Answer, Attempt, Attempted, Author, Caller, Decision, Evidence, Grant, Request, RequestState, Setting,
    Subject, Terms,
};
pub use policy_queries::{active_grants, level_for, levels_for, waiting_requests};

pub const MIGRATIONS: &[huxflux_store::Migration] = &[
    huxflux_store::Migration {
        feature: "policy",
        version: 1,
        sql: include_str!("../migrations/0001_policy.sql"),
    },
    huxflux_store::Migration {
        feature: "policy",
        version: 2,
        sql: include_str!("../migrations/0002_request_seq.sql"),
    },
];
