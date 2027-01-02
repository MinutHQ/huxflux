use huxflux_store::Migration;

const fn migration(version: u32, sql: &'static str) -> Migration {
    Migration { feature: "agents", version, sql }
}

pub const MIGRATIONS: &[Migration] = &[
    migration(1, include_str!("../migrations/0001_agents.sql")),
    migration(2, include_str!("../migrations/0002_settings.sql")),
    migration(3, include_str!("../migrations/0003_approvals.sql")),
    migration(4, include_str!("../migrations/0004_files.sql")),
    migration(5, include_str!("../migrations/0005_news.sql")),
    migration(6, include_str!("../migrations/0006_names.sql")),
    migration(7, include_str!("../migrations/0007_limits.sql")),
    migration(8, include_str!("../migrations/0008_harnesses.sql")),
    migration(9, include_str!("../migrations/0009_last_turns.sql")),
    migration(10, include_str!("../migrations/0010_usage_limits.sql")),
    migration(11, include_str!("../migrations/0011_turn_times.sql")),
    migration(12, include_str!("../migrations/0012_choices.sql")),
    migration(13, include_str!("../migrations/0013_versions.sql")),
    migration(14, include_str!("../migrations/0014_copies.sql")),
    migration(15, include_str!("../migrations/0015_context.sql")),
    migration(16, include_str!("../migrations/0016_connections.sql")),
    migration(17, include_str!("../migrations/0017_reading.sql")),
    migration(18, include_str!("../migrations/0018_commands.sql")),
    migration(19, include_str!("../migrations/0019_secrets.sql")),
    migration(20, include_str!("../migrations/0020_times.sql")),
    migration(21, include_str!("../migrations/0021_authors.sql")),
    migration(22, include_str!("../migrations/0022_tags.sql")),
    migration(23, include_str!("../migrations/0023_questions.sql")),
    migration(24, include_str!("../migrations/0024_accounts.sql")),
    migration(25, include_str!("../migrations/0025_archive.sql")),
    migration(26, include_str!("../migrations/0026_new_chats.sql")),
    migration(27, include_str!("../migrations/0027_repositories.sql")),
    migration(28, include_str!("../migrations/0028_archiving.sql")),
    migration(29, include_str!("../migrations/0029_doing.sql")),
    migration(30, include_str!("../migrations/0030_entry_ends.sql")),
    migration(31, include_str!("../migrations/0031_favourites.sql")),
    migration(32, include_str!("../migrations/0032_replies.sql")),
    migration(33, include_str!("../migrations/0033_pins.sql")),
    migration(34, include_str!("../migrations/0034_unreported.sql")),
];
