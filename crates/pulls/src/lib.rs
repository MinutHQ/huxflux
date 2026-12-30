//! Pull requests, reviews and checks, for any code host.

mod commands {
    pub(crate) mod add_opened;
    pub(crate) mod link_pull;
    pub(crate) mod pass_on_news;
    pub(crate) mod refresh_pull;
    pub(crate) mod unlink_pull;
}
mod pulls_answers;
mod pulls_host;
mod pulls_http;
mod pulls_match;
mod pulls_model;
mod pulls_news;
mod pulls_open;
mod pulls_queries;
mod pulls_queue;
mod pulls_reactions;
mod pulls_schedule;
mod pulls_store;

pub use commands::{
    link_pull::link_pull, pass_on_news::pass_on_news, refresh_pull::refresh_pull, unlink_pull::unlink_pull,
};
pub use pulls_host::{
    Answer, Author, Changes, Check, CheckState, CodeHost, Comment, Description, Details, FoundRepository,
    HostCapability, HostError, HostErrorKind, Merge, Mergeable, NewPull, PullState, Reason, Request, Review,
    ReviewState, Summary, Thread, Used,
};
pub use pulls_http::routes;
pub use pulls_model::{
    CodeHosts, Held, HeldReason, HostState, Link, Pull, PullAddress, PullDetails, Trouble,
};
pub use pulls_open::{OpenPull, open_pull};
pub use pulls_queries::{pull, pulls, pulls_of, signed_out};
pub use pulls_queue::{PullsService, Queue, Step};
pub use pulls_reactions::PullsListener;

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
];
