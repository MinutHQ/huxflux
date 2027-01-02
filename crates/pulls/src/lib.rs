//! Pull requests, reviews and checks, for any code host.

mod pulls_events;
mod commands {
    pub(crate) mod add_opened;
    pub(crate) mod check_code_host;
    pub(crate) mod link_pull;
    pub(crate) mod pass_on_news;
    pub(crate) mod refresh_pull;
    pub(crate) mod set_pull_news;
    pub(crate) mod unlink_pull;
}
mod pulls_answers;
mod pulls_ask;
mod pulls_blockers;
mod pulls_checks;
mod pulls_code_hosts;
mod pulls_host;
mod pulls_http;
mod pulls_match;
mod pulls_merge;
mod pulls_merged;
mod pulls_merges_store;
mod pulls_model;
mod pulls_news;
mod pulls_news_http;
mod pulls_news_store;
mod pulls_open;
mod pulls_queries;
mod pulls_queue;
mod pulls_reactions;
mod pulls_review;
mod pulls_schedule;
mod pulls_store;

pub use commands::{
    check_code_host::check_code_host, link_pull::link_pull, pass_on_news::pass_on_news,
    refresh_pull::refresh_pull, set_pull_news::set_pull_news, unlink_pull::unlink_pull,
};
pub use pulls_blockers::{Blocker, MergeMethod, MergeOptions, MergeOrder, MergeState, Merging, Requirement};
pub use pulls_checks::ChecksState;
pub use pulls_code_hosts::{CodeHosts, PullAddress};
pub use pulls_events::PullEvent;
pub use pulls_host::{
    Answer, Author, Changes, Check, CheckState, CodeHost, Comment, Description, Details, FoundRepository,
    HostCapability, HostError, HostErrorKind, Merge, Mergeable, NewPull, PullState, Reason, Request, Review,
    ReviewRequest, ReviewState, Summary, Thread,
};
pub use pulls_http::routes;
pub use pulls_merge::{MergeOutcome, MergeProgress, MergePull, UserMerge, merge_options, merge_pull};
pub use pulls_merged::AfterMerge;
pub use pulls_model::{Held, HeldReason, HostState, Link, Pull, PullDetails, Trouble};
pub use pulls_news::PullNews;
pub use pulls_open::{OpenPull, open_pull};
pub use pulls_queries::{host_states, pull, pull_news, pulls, pulls_in_project, pulls_of, signed_out};
pub use pulls_queue::{PullsService, Queue, Step};
pub use pulls_reactions::PullsListener;
pub use pulls_review::{ask_reviewers, set_draft};

pub const MIGRATIONS: &[huxflux_store::Migration] = &[
    huxflux_store::Migration {
        feature: "pulls",
        version: 1,
        sql: include_str!("../migrations/0001_pulls.sql"),
    },
    huxflux_store::Migration {
        feature: "pulls",
        version: 2,
        sql: include_str!("../migrations/0002_wanted.sql"),
    },
    huxflux_store::Migration {
        feature: "pulls",
        version: 3,
        sql: include_str!("../migrations/0003_merges.sql"),
    },
    huxflux_store::Migration {
        feature: "pulls",
        version: 4,
        sql: include_str!("../migrations/0004_news.sql"),
    },
    huxflux_store::Migration {
        feature: "pulls",
        version: 5,
        sql: include_str!("../migrations/0005_checks.sql"),
    },
];
