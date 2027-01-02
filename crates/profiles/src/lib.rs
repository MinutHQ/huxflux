//! What agents can reach: named limits, and who has which.

mod profiles_events;
mod commands {
    pub(crate) mod create_credential;
    pub(crate) mod create_profile;
    pub(crate) mod give_access;
    pub(crate) mod give_credential;
    pub(crate) mod remove_credential;
    pub(crate) mod remove_profile;
    pub(crate) mod set_access;
    pub(crate) mod update_profile;
}
mod profiles_credentials;
mod profiles_credentials_http;
mod profiles_credentials_store;
mod profiles_given;
mod profiles_http;
mod profiles_model;
mod profiles_queries;
mod profiles_standard;
mod profiles_store;
mod profiles_words;

pub use commands::{
    create_credential::{create_credential, update_credential},
    create_profile::create_profile,
    give_access::{copy_access, give_access},
    give_credential::{give_credential, take_back_credential},
    remove_credential::remove_credential,
    remove_profile::remove_profile,
    set_access::set_access,
    update_profile::update_profile,
};
pub use profiles_credentials::{Credential, CredentialContent, NewCredential, SentAs};
pub use profiles_events::ProfileEvent;
pub use profiles_given::GivenTo;
pub use profiles_http::routes;
pub use profiles_model::{Access, AccessInfo, Profile, ProfileContent};
pub use profiles_queries::{
    access_in, access_of, check_reach, chosen_limits, credential, credential_header, credential_uses,
    given_on, limits_of, limits_of_sandbox, limits_on, may_work_in, note_turn, profiles, with_given_on,
};

pub const MIGRATIONS: &[huxflux_store::Migration] = &[
    huxflux_store::Migration {
        feature: "profiles",
        version: 1,
        sql: include_str!("../migrations/0001_profiles.sql"),
    },
    huxflux_store::Migration {
        feature: "profiles",
        version: 2,
        sql: include_str!("../migrations/0002_credentials.sql"),
    },
    huxflux_store::Migration {
        feature: "profiles",
        version: 3,
        sql: include_str!("../migrations/0003_browser.sql"),
    },
    huxflux_store::Migration {
        feature: "profiles",
        version: 4,
        sql: include_str!("../migrations/0004_sealed.sql"),
    },
    huxflux_store::Migration {
        feature: "profiles",
        version: 5,
        sql: include_str!("../migrations/0005_given.sql"),
    },
    huxflux_store::Migration {
        feature: "profiles",
        version: 6,
        sql: include_str!("../migrations/0006_last_turn.sql"),
    },
    huxflux_store::Migration {
        feature: "profiles",
        version: 7,
        sql: include_str!("../migrations/0007_runs_in.sql"),
    },
    huxflux_store::Migration {
        feature: "profiles",
        version: 8,
        sql: include_str!("../migrations/0008_chrome.sql"),
    },
];

/// Deletes what can't be read anymore, for when the key of what is encrypted is lost.
pub const FORGET_SECRETS: &str = include_str!("../migrations/forget_secrets.sql");

/// Every saved secret, one in each row. Texts in JSON count by themselves. For taking them out of a report.
pub const SAVED_SECRETS: &str = include_str!("../migrations/saved_secrets.sql");
