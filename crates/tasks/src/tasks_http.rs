use axum::{Extension, Json, extract::State};
use huxflux_kernel::{AgentId, ChangeId, CommentId, Error, ProjectId, RepositoryId, Result, TaskId};
use huxflux_policy::{Attempted, Caller};
use huxflux_store::Tx;
use huxflux_web::{Body, Command, Created, Failed, Id, Query, Reply, Snapshot, Web};
use serde::Deserialize;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    commands::{
        assign_task::{MayStart, assign_task},
        block_task::block_task,
        change_task::change_task,
        check_task::check_task,
        close_task::close_task,
        comment_task::comment_task,
        continue_task::continue_task,
        create_task::create_task,
        finish_task::finish_task,
        go_on_with_task::go_on_with_task,
        order_task::order_task,
        reopen_task::reopen_task,
        review_task::review_task,
        undo_change::undo_change,
    },
    tasks_model::{Assignee, NewTask, Review, Task, TaskChange, TaskDetails},
    tasks_queries::{self, Filter},
};

const MAX_PAGE: u32 = 200;

pub fn routes(may_start: MayStart) -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(list, create))
        .routes(routes!(list_finished))
        .routes(routes!(get, edit))
        .routes(routes!(assign))
        .routes(routes!(move_to))
        .routes(routes!(review))
        .routes(routes!(order))
        .routes(routes!(comment))
        .routes(routes!(undo))
        .routes(routes!(go_on))
        .layer(Extension(may_start))
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct Listing {
    project: Option<ProjectId>,
    repository: Option<RepositoryId>,
    /// Only those that need the user.
    #[serde(default)]
    needs_attention: bool,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct Page {
    /// The `number` of the last task you have. Without it, the newest are returned.
    before: Option<u32>,
    /// At most 200.
    #[param(default = 50)]
    limit: Option<u32>,
}

#[derive(Debug, Deserialize, ToSchema)]
#[serde(tag = "to", rename_all = "snake_case")]
enum Move {
    /// The work is finished, so run its gates.
    Checking,
    /// It can't go on.
    Blocked { reason: String },
    /// End a block. The worker gets the text.
    Working { text: Option<String> },
    /// It is done, whatever the gates say.
    Done,
    /// It won't be done.
    Closed,
    /// Back on the board, without a worker.
    Open,
}

#[derive(Debug, Deserialize, ToSchema)]
struct Order {
    /// The task that comes right after it. Without one, it moves to the end.
    before: Option<TaskId>,
}

#[derive(Debug, Deserialize, ToSchema)]
struct NewComment {
    text: String,
}

/// List the unfinished tasks in the order of the board, with what their workers do now.
#[utoipa::path(get, path = "/v1/tasks", tag = "tasks", params(Listing),
    responses((status = 200, body = Snapshot<Vec<Task>>)))]
async fn list(
    State(web): State<Web>,
    Query(listing): Query<Listing>,
) -> Result<Json<Snapshot<Vec<Task>>>, Failed> {
    let Listing { project, repository, needs_attention } = listing;
    let filter = Filter { project, repository, needs_attention };
    web.read(move |connection| tasks_queries::tasks(connection, &filter)).await
}

/// List the tasks that are done or closed, newest first.
#[utoipa::path(get, path = "/v1/tasks/finished", tag = "tasks", params(Page),
    responses((status = 200, body = Snapshot<Vec<Task>>)))]
async fn list_finished(
    State(web): State<Web>,
    Query(page): Query<Page>,
) -> Result<Json<Snapshot<Vec<Task>>>, Failed> {
    let limit = page.limit.unwrap_or(50).min(MAX_PAGE);
    web.read(move |connection| tasks_queries::finished_tasks(connection, page.before, limit)).await
}

/// Create a task. No worker starts on it until you assign it.
#[utoipa::path(post, path = "/v1/tasks", tag = "tasks", request_body = NewTask,
    responses((status = 200, body = Created<TaskId>)))]
async fn create(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(new, command): Body<NewTask>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| Ok(Created { id: create_task(tx, caller, new)? })).await
}

/// Get a task with its text, comments and history.
#[utoipa::path(get, path = "/v1/tasks/{id}", tag = "tasks", params(("id" = TaskId, Path)),
    responses((status = 200, body = Snapshot<TaskDetails>)))]
async fn get(State(web): State<Web>, Id(id): Id<TaskId>) -> Result<Json<Snapshot<TaskDetails>>, Failed> {
    web.read(move |connection| tasks_queries::task(connection, id)).await
}

/// Change what a task says, depends on or has to pass. Its worker is told about a new title or text.
#[utoipa::path(post, path = "/v1/tasks/{id}", tag = "tasks", params(("id" = TaskId, Path)),
    request_body = TaskChange, responses((status = 204)))]
async fn edit(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<TaskId>,
    Body(new, command): Body<TaskChange>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| change_task(tx, caller, id, new)).await
}

/// Give a task to a new or existing worker, which starts on it. Returns the worker.
#[utoipa::path(post, path = "/v1/tasks/{id}/assign", tag = "tasks", params(("id" = TaskId, Path)),
    request_body = Assignee, responses((status = 200, body = Created<AgentId>)))]
async fn assign(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(may_start): Extension<MayStart>,
    Id(id): Id<TaskId>,
    Body(to, command): Body<Assignee>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| match assign_task(tx, caller, id, to, may_start)? {
        Attempted::Done(id) => Ok(Created { id }),
        // Only agents need permission, and they don't use this API.
        Attempted::NotAllowed(_) => Err(Error::denied("not_allowed", "The policy doesn't allow this.")),
    })
    .await
}

/// Move a task to another state.
#[utoipa::path(post, path = "/v1/tasks/{id}/state", tag = "tasks", params(("id" = TaskId, Path)),
    request_body = Move, responses((status = 204)))]
async fn move_to(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<TaskId>,
    Body(to, command): Body<Move>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| moved(tx, caller, id, to)).await
}

fn moved(tx: &mut Tx<'_>, caller: Caller, id: TaskId, to: Move) -> Result<()> {
    match to {
        Move::Checking => check_task(tx, caller, id),
        Move::Blocked { reason } => block_task(tx, caller, id, &reason),
        Move::Working { text } => continue_task(tx, caller, id, text.as_deref()),
        Move::Done => finish_task(tx, caller, id),
        Move::Closed => close_task(tx, caller, id),
        Move::Open => reopen_task(tx, caller, id),
    }
}

/// Accept the work that was checked, or send it back to the worker.
#[utoipa::path(post, path = "/v1/tasks/{id}/review", tag = "tasks", params(("id" = TaskId, Path)),
    request_body = Review, responses((status = 204)))]
async fn review(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<TaskId>,
    Body(new, command): Body<Review>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| review_task(tx, caller, id, &new)).await
}

/// Move a task on the board.
#[utoipa::path(post, path = "/v1/tasks/{id}/order", tag = "tasks", params(("id" = TaskId, Path)),
    request_body = Order, responses((status = 204)))]
async fn order(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<TaskId>,
    Body(new, command): Body<Order>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| order_task(tx, caller, id, new.before)).await
}

/// Add a comment. It wakes nobody.
#[utoipa::path(post, path = "/v1/tasks/{id}/comments", tag = "tasks", params(("id" = TaskId, Path)),
    request_body = NewComment, responses((status = 200, body = Created<CommentId>)))]
async fn comment(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<TaskId>,
    Body(new, command): Body<NewComment>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| Ok(Created { id: comment_task(tx, caller, id, &new.text)? })).await
}

/// Undo a change to the title, text, repository, dependencies or gates of a task.
#[utoipa::path(post, path = "/v1/task-changes/{id}/undo", tag = "tasks", params(("id" = ChangeId, Path)),
    responses((status = 204)))]
async fn undo(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<ChangeId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| undo_change(tx, caller, id)).await
}

/// Let the worker go on, although the issue of its task is done, closed or deleted.
#[utoipa::path(post, path = "/v1/tasks/{id}/go-on", tag = "tasks", params(("id" = TaskId, Path)),
    responses((status = 204)))]
async fn go_on(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<TaskId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| go_on_with_task(tx, caller, id)).await
}
