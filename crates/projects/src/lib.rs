//! Projects: a goal, its limits, its leader and how finished work comes together.

mod projects_events;
mod commands {
    pub(crate) mod answer_proposal;
    pub(crate) mod change_project;
    pub(crate) mod create_project;
    pub(crate) mod merge_into;
    pub(crate) mod move_project;
    pub(crate) mod pin_project;
    pub(crate) mod set_leader;
    pub(crate) mod start_project;
}
mod projects_attention;
mod projects_flow;
mod projects_http;
mod projects_merging;
mod projects_model;
mod projects_news;
mod projects_proposal;
mod projects_queries;
mod projects_reached;
mod projects_reactions;
mod projects_service;
mod projects_store;
mod projects_tools;
mod projects_worker_tools;

pub use commands::{
    answer_proposal::answer_proposal,
    change_project::change_project,
    create_project::create_project,
    merge_into::{Work, merge_into},
    move_project::move_project,
    pin_project::pin_project,
    set_leader::set_leader,
    start_project::start_project,
};
pub use projects_attention::Attention;
pub use projects_events::ProjectEvent;
pub use projects_http::routes;
pub use projects_merging::may_start;
pub use projects_model::{
    NewLeader, NewProject, Project, ProjectChange, ProjectLeader, ProjectMerge, ProjectMergeState,
    ProjectState,
};
pub use projects_proposal::{PlannedUse, Proposal, ProposalAnswer};
pub use projects_queries::{project, projects, waiting_projects};
pub use projects_service::ProjectsService;
pub use projects_tools::tools;

pub const MIGRATIONS: &[huxflux_store::Migration] = &[
    huxflux_store::Migration {
        feature: "projects",
        version: 1,
        sql: include_str!("../migrations/0001_projects.sql"),
    },
    huxflux_store::Migration {
        feature: "projects",
        version: 2,
        sql: include_str!("../migrations/0002_patient_news.sql"),
    },
    huxflux_store::Migration {
        feature: "projects",
        version: 3,
        sql: include_str!("../migrations/0003_reached.sql"),
    },
    huxflux_store::Migration {
        feature: "projects",
        version: 4,
        sql: include_str!("../migrations/0004_link.sql"),
    },
    huxflux_store::Migration {
        feature: "projects",
        version: 5,
        sql: include_str!("../migrations/0005_pinned.sql"),
    },
];
