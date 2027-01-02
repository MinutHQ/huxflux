//! Agents, their turns, queued messages and questions.

mod agents_access;
mod agents_accounts;
mod agents_activity;
mod agents_archive_flow;
mod agents_archive_http;
mod agents_archive_store;
mod agents_archiving;
mod agents_archiving_flow;
mod agents_archiving_http;
mod agents_archiving_store;
mod agents_authors;
mod agents_callers;
mod agents_choices;
mod agents_choices_http;
mod agents_choices_store;
mod agents_commands;
mod agents_commands_http;
mod agents_commands_store;
mod agents_connections;
mod agents_copies;
mod agents_copies_store;
mod agents_defaults;
mod agents_defaults_http;
mod agents_defaults_store;
mod agents_doing;
mod agents_doing_service;
mod agents_doing_store;
mod agents_earlier;
mod agents_earlier_store;
mod agents_emoji;
mod agents_emoji_http;
mod agents_emoji_store;
mod agents_entries;
mod agents_entry_store;
mod agents_events;
mod agents_favourites;
mod agents_favourites_http;
mod agents_favourites_store;
mod agents_files;
mod agents_files_store;
mod agents_flow;
mod agents_handover;
mod agents_harness_store;
mod agents_http;
mod agents_in_use;
mod agents_limits;
mod agents_limits_store;
mod agents_list_store;
mod agents_model;
mod agents_moving;
mod agents_moving_http;
mod agents_names;
mod agents_naming;
mod agents_naming_flow;
mod agents_naming_http;
mod agents_naming_store;
mod agents_offered;
mod agents_offered_http;
mod agents_offers;
mod agents_queries;
mod agents_reactions;
mod agents_reading;
mod agents_reading_flow;
mod agents_reading_http;
mod agents_reading_store;
mod agents_replies;
mod agents_repositories_http;
mod agents_rows;
mod agents_seat;
mod agents_secrets;
mod agents_secrets_http;
mod agents_secrets_queries;
mod agents_secrets_store;
mod agents_sessions;
mod agents_store;
mod agents_tags;
mod agents_tags_flow;
mod agents_tags_http;
mod agents_tags_store;
mod agents_tools;
mod agents_transcript_http;
mod agents_turn;
mod agents_turns_store;
mod agents_usage;
mod agents_usage_flow;
mod agents_usage_service;
mod agents_usage_store;
mod agents_versions;
mod agents_versions_flow;
mod agents_versions_http;
mod agents_versions_store;
mod agents_work;
mod commands {
    pub(crate) mod add_repository;
    pub(crate) mod answer_approval;
    pub(crate) mod answer_limit;
    pub(crate) mod answer_question;
    pub(crate) mod answer_secret;
    pub(crate) mod answer_talk;
    pub(crate) mod answer_words;
    pub(crate) mod archive_agent;
    pub(crate) mod ask_for_secret;
    pub(crate) mod cancel_message;
    pub(crate) mod change_harness;
    pub(crate) mod change_repository;
    pub(crate) mod choose_for_worker;
    pub(crate) mod continue_elsewhere;
    pub(crate) mod copy_agent;
    pub(crate) mod create_agent;
    pub(crate) mod delete_agent;
    pub(crate) mod delete_credential;
    pub(crate) mod dismiss_failure;
    pub(crate) mod dismiss_mention;
    pub(crate) mod fetch_file;
    pub(crate) mod go_back;
    pub(crate) mod import_agent;
    pub(crate) mod mark_read;
    pub(crate) mod mark_unread;
    pub(crate) mod open_version;
    pub(crate) mod pin_agent;
    pub(crate) mod react;
    pub(crate) mod remove_repository;
    pub(crate) mod rename_agent;
    pub(crate) mod restore_agent;
    pub(crate) mod send_message;
    pub(crate) mod set_archiving;
    pub(crate) mod set_choices;
    pub(crate) mod set_favourite_models;
    pub(crate) mod set_limits;
    pub(crate) mod set_naming;
    pub(crate) mod set_new_chats;
    pub(crate) mod set_reactions;
    pub(crate) mod set_settings;
    pub(crate) mod stop_agent;
    pub(crate) mod tell_agent;
}

pub use agents_access::{access, reach};
pub use agents_activity::Activity;
pub use agents_archiving::{Archiving, ArchivingChange, archiving};
pub use agents_archiving_flow::{work_goes_on, work_merged};
pub use agents_choices::{AllowedHarness, Choice, Choices, Wanted, check_reason};
pub use agents_commands::{AsCommand, Commands, CommandsFrom, commands};
pub use agents_connections::{agents_of, go_on_for, tokens_of_connection};
pub use agents_copies::NewCopy;
pub use agents_defaults::{NewChats, new_chats};
pub use agents_doing::Doing;
pub use agents_doing_service::DoingService;
pub use agents_earlier::{EarlierAgent, EarlierMessage, EarlierSession, EarlierTurn, Happened};
pub use agents_emoji::{ReactedBy, Reaction};
pub use agents_entries::{ChatTurn, Entry, transcript_after, transcript_around};
pub use agents_events::AgentEvent;
pub use agents_favourites::{FavouriteModel, FavouriteModels, favourite_models};
pub use agents_http::{machine_routes, routes};
pub use agents_in_use::InUse;
pub use agents_limits::{Limits, Tokens, busy_workers, check_room, limits, tokens_of_project};
pub use agents_model::{
    Agent, AgentFile, Delivery, LastTurn, Message, MessageState, NewAgent, NewAttachment, NewMessage,
    Question, Settings, TurnResult,
};
pub use agents_moving::leave_machine;
pub use agents_naming::{NameSource, NamedBy, Naming, NamingUse};
pub use agents_offered::{HarnessSettings, KnownSetting, KnownSettings, OfferedFrom, harness_settings};
pub use agents_offers::{check_planned, choice_for, choices, choices_in, offers};
pub use agents_queries::{
    accounts_at_limit, agent, agent_in, agent_with_session, agents, agents_at_work, agents_in_list, context,
    files, had_turn, is_active, is_kept, last_turns, naming, new_line_name, open_questions, points,
    quiet_since, said_in, said_last, settings, switch_cost, transcript, turn_on, turn_result,
    turn_started_by, turns, user_message, versions, waiting_messages,
};
pub use agents_reactions::AgentsListener;
pub use agents_reading::Reading;
pub use agents_reading_flow::{reading, readings};
pub use agents_replies::NewReply;
pub use agents_seat::Seat;
pub use agents_secrets::{SecretAnswer, SecretFor, SecretRequest, SecretState, WantedSecret};
pub use agents_secrets_queries::{secret_choices, waiting_secrets, waits_for_secret};
pub use agents_sessions::{Context, SwitchCost, TurnPlace};
pub use agents_tags::{HeldTalk, Mention, ToBot, tags_of_bot};
pub use agents_tags_flow::{
    held_talks, is_talk_held, leave_words, open_mentions, waiting_for_bots, words_for_bot, work_finished,
};
pub use agents_tools::tools;
pub use agents_turn::TurnState;
pub use agents_usage::{LimitChoice, USAGE_LIMIT, UsageLimit};
pub use agents_usage_service::UsageService;
pub use agents_versions::{Point, Version};
pub use agents_work::{Work, WorkState, work_for};
pub use commands::{
    add_repository::add_repository,
    answer_approval::answer_approval,
    answer_limit::answer_limit,
    answer_question::answer_question,
    answer_secret::answer_secret,
    answer_talk::answer_talk,
    answer_words::answer_words,
    archive_agent::archive_agent,
    cancel_message::cancel_message,
    change_harness::change_harness,
    change_repository::change_repository,
    choose_for_worker::choose_for_worker,
    continue_elsewhere::continue_elsewhere,
    copy_agent::copy_agent,
    create_agent::create_agent,
    delete_agent::delete_agent,
    delete_credential::delete_credential,
    dismiss_failure::dismiss_failure,
    dismiss_mention::dismiss_mention,
    fetch_file::fetch_file,
    go_back::go_back,
    import_agent::import_agent,
    mark_read::mark_read,
    mark_unread::mark_unread,
    open_version::open_version,
    pin_agent::pin_agent,
    react::{NewReaction, react},
    remove_repository::remove_repository,
    rename_agent::rename_agent,
    restore_agent::restore_agent,
    send_message::send_message,
    set_archiving::{change_archiving, set_archiving},
    set_choices::set_choices,
    set_favourite_models::set_favourite_models,
    set_limits::set_limits,
    set_naming::set_naming,
    set_new_chats::set_new_chats,
    set_reactions::set_reactions,
    set_settings::set_settings,
    stop_agent::stop_agent,
    tell_agent::tell_agent,
};

pub const MIGRATIONS: &[huxflux_store::Migration] = &[
    huxflux_store::Migration {
        feature: "agents",
        version: 1,
        sql: include_str!("../migrations/0001_agents.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 2,
        sql: include_str!("../migrations/0002_settings.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 3,
        sql: include_str!("../migrations/0003_approvals.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 4,
        sql: include_str!("../migrations/0004_files.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 5,
        sql: include_str!("../migrations/0005_news.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 6,
        sql: include_str!("../migrations/0006_names.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 7,
        sql: include_str!("../migrations/0007_limits.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 8,
        sql: include_str!("../migrations/0008_harnesses.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 9,
        sql: include_str!("../migrations/0009_last_turns.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 10,
        sql: include_str!("../migrations/0010_usage_limits.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 11,
        sql: include_str!("../migrations/0011_turn_times.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 12,
        sql: include_str!("../migrations/0012_choices.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 13,
        sql: include_str!("../migrations/0013_versions.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 14,
        sql: include_str!("../migrations/0014_copies.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 15,
        sql: include_str!("../migrations/0015_context.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 16,
        sql: include_str!("../migrations/0016_connections.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 17,
        sql: include_str!("../migrations/0017_reading.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 18,
        sql: include_str!("../migrations/0018_commands.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 19,
        sql: include_str!("../migrations/0019_secrets.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 20,
        sql: include_str!("../migrations/0020_times.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 21,
        sql: include_str!("../migrations/0021_authors.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 22,
        sql: include_str!("../migrations/0022_tags.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 23,
        sql: include_str!("../migrations/0023_questions.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 24,
        sql: include_str!("../migrations/0024_accounts.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 25,
        sql: include_str!("../migrations/0025_archive.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 26,
        sql: include_str!("../migrations/0026_new_chats.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 27,
        sql: include_str!("../migrations/0027_repositories.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 28,
        sql: include_str!("../migrations/0028_archiving.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 29,
        sql: include_str!("../migrations/0029_doing.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 30,
        sql: include_str!("../migrations/0030_entry_ends.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 31,
        sql: include_str!("../migrations/0031_favourites.sql"),
    },
    huxflux_store::Migration {
        feature: "agents",
        version: 32,
        sql: include_str!("../migrations/0032_replies.sql"),
    },
];
