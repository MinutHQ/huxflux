//! What agents make for people to look at: its versions, comments and safe viewing.

mod artifacts_access;
mod artifacts_app_http;
mod artifacts_app_page;
mod artifacts_events;
mod artifacts_export_http;
mod artifacts_http;
mod artifacts_kinds;
mod artifacts_model;
mod artifacts_pack;
mod artifacts_page;
mod artifacts_policy;
mod artifacts_protocol;
mod artifacts_queries;
mod artifacts_records_queries;
mod artifacts_records_store;
mod artifacts_sharing_store;
mod artifacts_store;
mod artifacts_tools;
mod artifacts_versions_store;
mod artifacts_view;
mod artifacts_view_http;
mod artifacts_visitor;
mod artifacts_worker;
mod commands {
    pub(crate) mod add_record;
    pub(crate) mod allow_agents;
    pub(crate) mod change_comment;
    pub(crate) mod change_record;
    pub(crate) mod comment_artifact;
    pub(crate) mod copy_artifact;
    pub(crate) mod delete_version;
    pub(crate) mod give_artifact;
    pub(crate) mod keep_copy;
    pub(crate) mod merge_edits;
    pub(crate) mod publish_artifact;
    pub(crate) mod receive_version;
    pub(crate) mod remove_artifact;
    pub(crate) mod remove_comment;
    pub(crate) mod remove_record;
    pub(crate) mod save_edited;
    pub(crate) mod send_comments;
    pub(crate) mod set_artifact_settings;
}

pub use artifacts_events::ArtifactEvent;
pub use artifacts_http::routes;
pub use artifacts_kinds::{Form, Kind, kind_named, kinds};
pub use artifacts_model::{
    Artifact, ArtifactDetails, ArtifactSettings, Comment, NewComment, NewVersion, Origin, Place, Published,
    ReceivedFile, Version,
};
pub use artifacts_protocol::{
    NO_PROJECT, check_shared_file, history, limits, missing_files, shared, shared_artifact, shared_comments,
    shared_version,
};
pub use artifacts_queries::{
    Filter, Made, artifact, artifact_with_number, artifacts, given_to, made_since, manifest, manifest_for,
    settings,
};
pub use artifacts_records_queries::{record_changes, records};
pub use artifacts_tools::{TOOL_NAMES, tools};
pub use artifacts_view::Views;
pub use artifacts_view_http::view_routes;
pub use artifacts_visitor::{Visitor, rights_of, space_not_found, user_here, user_name};
pub use artifacts_worker::{DATA_TOOL, offer_data_tool, worker_asks};
pub use commands::{
    add_record::add_record,
    allow_agents::allow_agents,
    change_comment::{change_comment, delete_comment},
    change_record::{RecordChange, change_record},
    comment_artifact::{comment_artifact, comment_from_elsewhere},
    copy_artifact::copy_artifact,
    delete_version::delete_version,
    give_artifact::{Gift, GivenTo, Receiver, give_artifact},
    keep_copy::{Copied, drop_copy, keep_copy, set_home_rights},
    publish_artifact::publish_artifact,
    receive_version::{Incoming, Target, receive_version},
    remove_artifact::{remove_artifact, remove_shared},
    remove_comment::remove_comment,
    remove_record::{forget_removed_records, remove_record},
    save_edited::{Edited, save_edited, text_of, to_edit},
    send_comments::send_comments,
    set_artifact_settings::set_artifact_settings,
};

pub const MIGRATIONS: &[huxflux_store::Migration] = &[
    huxflux_store::Migration {
        feature: "artifacts",
        version: 1,
        sql: include_str!("../migrations/0001_artifacts.sql"),
    },
    huxflux_store::Migration {
        feature: "artifacts",
        version: 2,
        sql: include_str!("../migrations/0002_hidden_files.sql"),
    },
    huxflux_store::Migration {
        feature: "artifacts",
        version: 3,
        sql: include_str!("../migrations/0003_protocol.sql"),
    },
    huxflux_store::Migration {
        feature: "artifacts",
        version: 4,
        sql: include_str!("../migrations/0004_who_pushed.sql"),
    },
    huxflux_store::Migration {
        feature: "artifacts",
        version: 5,
        sql: include_str!("../migrations/0005_keys.sql"),
    },
    huxflux_store::Migration {
        feature: "artifacts",
        version: 6,
        sql: include_str!("../migrations/0006_edited.sql"),
    },
];
