//! What agents make for people to look at: its versions, comments and safe viewing.

mod artifacts_access;
mod artifacts_app_http;
mod artifacts_http;
mod artifacts_kinds;
mod artifacts_model;
mod artifacts_pack;
mod artifacts_page;
mod artifacts_policy;
mod artifacts_queries;
mod artifacts_store;
mod artifacts_tools;
mod artifacts_view;
mod artifacts_view_http;
mod commands {
    pub(crate) mod comment_artifact;
    pub(crate) mod publish_artifact;
    pub(crate) mod remove_artifact;
    pub(crate) mod remove_comment;
    pub(crate) mod send_comments;
    pub(crate) mod set_artifact_settings;
}

pub use artifacts_http::routes;
pub use artifacts_kinds::{Form, Kind, kind_named, kinds};
pub use artifacts_model::{
    Artifact, ArtifactDetails, ArtifactSettings, Comment, NewComment, NewVersion, Place, Published,
    ReceivedFile, Version,
};
pub use artifacts_queries::{
    Filter, Made, artifact, artifact_with_number, artifacts, made_since, manifest, settings,
};
pub use artifacts_tools::{TOOL_NAMES, tools};
pub use artifacts_view::Views;
pub use artifacts_view_http::view_routes;
pub use commands::{
    comment_artifact::comment_artifact, publish_artifact::publish_artifact, remove_artifact::remove_artifact,
    remove_comment::remove_comment, send_comments::send_comments,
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
];
