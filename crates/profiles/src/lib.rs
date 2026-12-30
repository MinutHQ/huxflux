//! What agents can reach: named limits, and who has which.

mod commands {
    pub(crate) mod create_profile;
    pub(crate) mod give_access;
    pub(crate) mod remove_profile;
    pub(crate) mod set_access;
    pub(crate) mod update_profile;
}
mod profiles_http;
mod profiles_model;
mod profiles_queries;
mod profiles_standard;
mod profiles_store;
mod profiles_words;

pub use commands::{
    create_profile::create_profile,
    give_access::{copy_access, give_access},
    remove_profile::remove_profile,
    set_access::set_access,
    update_profile::update_profile,
};
pub use profiles_http::routes;
pub use profiles_model::{Access, AccessInfo, Profile, ProfileContent};
pub use profiles_queries::{access_in, access_of, limits_of, profiles};

pub const MIGRATIONS: &[huxflux_store::Migration] = &[huxflux_store::Migration {
    feature: "profiles",
    version: 1,
    sql: include_str!("../migrations/0001_profiles.sql"),
}];
