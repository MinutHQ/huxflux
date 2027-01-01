//! Tasks, their gates and the board.

mod tasks_events;
mod commands {
    pub(crate) mod accept_merged;
    pub(crate) mod assign_task;
    pub(crate) mod block_task;
    pub(crate) mod change_task;
    pub(crate) mod check_task;
    pub(crate) mod close_task;
    pub(crate) mod comment_task;
    pub(crate) mod continue_task;
    pub(crate) mod create_task;
    pub(crate) mod finish_task;
    pub(crate) mod order_task;
    pub(crate) mod reopen_task;
    pub(crate) mod return_task;
    pub(crate) mod review_task;
    pub(crate) mod set_project_gates;
    pub(crate) mod settle_repository;
    pub(crate) mod undo_change;
}
mod tasks_access;
mod tasks_attention;
mod tasks_checks;
mod tasks_choice;
mod tasks_choice_store;
mod tasks_flow;
mod tasks_history;
mod tasks_http;
mod tasks_model;
mod tasks_queries;
mod tasks_reactions;
mod tasks_state;
mod tasks_store;
mod tasks_tools;

pub use commands::{
    accept_merged::accept_merged,
    assign_task::{MayStart, assign_task},
    block_task::block_task,
    change_task::change_task,
    check_task::check_task,
    close_task::close_task,
    comment_task::{comment_as, comment_task},
    continue_task::continue_task,
    create_task::create_task,
    finish_task::finish_task,
    order_task::order_task,
    reopen_task::reopen_task,
    return_task::return_task,
    review_task::review_task,
    set_project_gates::set_project_gates,
    settle_repository::settle_repository,
    undo_change::undo_change,
};
pub use tasks_attention::Attention;
pub use tasks_checks::{Check, CheckState, Evidence};
pub use tasks_choice::{Confirmed, RepositoryChoice, RepositoryOption, Undecided};
pub use tasks_events::TaskEvent;
pub use tasks_http::routes;
pub use tasks_model::{
    ArtifactGate, Assignee, Blocked, Comment, Gate, NewTask, NewWorker, Review, Task, TaskChange,
    TaskDetails, TaskEdit, Unblocker, Worker,
};
pub use tasks_queries::{
    Filter, confirmed_repositories, finished_tasks, has_finished_work, passed_gates, project_gates, task,
    task_of, task_with_number, tasks, undecided, without_closed,
};
pub use tasks_reactions::TasksListener;
pub use tasks_state::TaskState;
pub use tasks_tools::{repository_named, tools};

pub const MIGRATIONS: &[huxflux_store::Migration] = &[
    huxflux_store::Migration {
        feature: "tasks",
        version: 1,
        sql: include_str!("../migrations/0001_tasks.sql"),
    },
    huxflux_store::Migration {
        feature: "tasks",
        version: 2,
        sql: include_str!("../migrations/0002_project_gates.sql"),
    },
    huxflux_store::Migration {
        feature: "tasks",
        version: 3,
        sql: include_str!("../migrations/0003_choice.sql"),
    },
    huxflux_store::Migration {
        feature: "tasks",
        version: 4,
        sql: include_str!("../migrations/0004_issue.sql"),
    },
    huxflux_store::Migration {
        feature: "tasks",
        version: 5,
        sql: include_str!("../migrations/0005_evidence.sql"),
    },
    huxflux_store::Migration {
        feature: "tasks",
        version: 6,
        sql: include_str!("../migrations/0006_rejected_artifacts.sql"),
    },
    huxflux_store::Migration {
        feature: "tasks",
        version: 7,
        sql: include_str!("../migrations/0007_link.sql"),
    },
];
