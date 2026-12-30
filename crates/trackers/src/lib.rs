//! Issues of any issue tracker, kept in step with tasks.

mod commands {
    pub(crate) mod add_issue;
    pub(crate) mod change_tracker;
    pub(crate) mod connect_tracker;
    pub(crate) mod disconnect_tracker;
    pub(crate) mod refresh_tracker;
    pub(crate) mod unlink_issue;
}
mod trackers_answers;
mod trackers_http;
mod trackers_model;
mod trackers_plan;
mod trackers_queries;
mod trackers_queue;
mod trackers_saved;
mod trackers_schedule;
mod trackers_settling;
mod trackers_store;
mod trackers_sync;
mod trackers_tracker;
mod trackers_wire;

pub use commands::{
    add_issue::add_issue, change_tracker::change_tracker, connect_tracker::connect_tracker,
    disconnect_tracker::disconnect_tracker, refresh_tracker::refresh_tracker, unlink_issue::unlink_issue,
};
pub use trackers_http::routes;
pub use trackers_model::{
    Connection, Filter, NewConnection, NewIssue, Overview, Sends, TrackerChange, Trouble,
};
pub use trackers_queries::{overview, signed_out};
pub use trackers_queue::{Queue, Step, TrackersService};
pub use trackers_tracker::{
    Access, Answer, Issue, IssueComment, IssueState, Issues, Page, Person, Target, Tracker, TrackerError,
    TrackerErrorKind, TrackerInfo, Trackers, find_key, pick,
};
pub use trackers_wire::{Reply, Wire};

pub const MIGRATIONS: &[huxflux_store::Migration] = &[huxflux_store::Migration {
    feature: "trackers",
    version: 1,
    sql: include_str!("../migrations/0001_trackers.sql"),
}];
