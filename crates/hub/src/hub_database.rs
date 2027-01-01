//! The one database of all features.

use std::path::{Path, PathBuf};

use anyhow::ensure;
use huxflux_store::Migration;

use crate::hub_home;

/// What the hub cleans up after features that are gone.
const HUB: &[Migration] =
    &[Migration { feature: "hub", version: 1, sql: include_str!("../migrations/0001_no_trackers.sql") }];

pub(crate) fn file(home: &Path) -> PathBuf {
    home.join("hub.db")
}

pub(crate) fn migrations() -> Vec<Migration> {
    [
        huxflux_web::MIGRATIONS,
        huxflux_policy::MIGRATIONS,
        huxflux_profiles::MIGRATIONS,
        huxflux_access::MIGRATIONS,
        huxflux_decisions::MIGRATIONS,
        huxflux_machines::MIGRATIONS,
        huxflux_sandboxes::MIGRATIONS,
        huxflux_files::MIGRATIONS,
        huxflux_workspaces::MIGRATIONS,
        huxflux_tools::MIGRATIONS,
        huxflux_plugins::MIGRATIONS,
        huxflux_agents::MIGRATIONS,
        huxflux_usage::MIGRATIONS,
        huxflux_sites::MIGRATIONS,
        huxflux_artifacts::MIGRATIONS,
        huxflux_pulls::MIGRATIONS,
        huxflux_tasks::MIGRATIONS,
        huxflux_projects::MIGRATIONS,
        huxflux_attention::MIGRATIONS,
        huxflux_notifications::MIGRATIONS,
        huxflux_remote::MIGRATIONS,
        huxflux_connections::MIGRATIONS,
        huxflux_exchange::MIGRATIONS,
        huxflux_links::MIGRATIONS,
        huxflux_importer::MIGRATIONS,
        HUB,
    ]
    .concat()
}

/// For when `hub.key` is lost, which encrypts them. The hub must not be running. Everything else stays.
pub async fn forget_secrets(home: &Path) -> anyhow::Result<()> {
    let database = file(home);
    ensure!(tokio::fs::try_exists(&database).await?, "there is no hub in {}", home.display());
    let _lock = hub_home::claim(home).await?;
    let forget = [
        huxflux_web::FORGET_SECRETS,
        huxflux_profiles::FORGET_SECRETS,
        huxflux_plugins::FORGET_SECRETS,
        huxflux_notifications::FORGET_SECRETS,
        huxflux_remote::FORGET_SECRETS,
        huxflux_connections::FORGET_SECRETS,
        huxflux_exchange::FORGET_SECRETS,
        huxflux_links::FORGET_SECRETS,
    ];
    huxflux_store::forget_secrets(&database, &migrations(), &forget)
}
