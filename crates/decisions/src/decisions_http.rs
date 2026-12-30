use axum::{Extension, Json, extract::State};
use huxflux_policy::Caller;
use huxflux_web::{Body, Command, Failed, Reply, Snapshot, Web};
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    commands::{connect_decider::connect_decider, disconnect_decider::disconnect_decider},
    decisions_asking::{self, ask},
    decisions_decider::Deciders,
    decisions_model::{Choice, NewConnection, Overview, Question},
};

/// These need an `Extension` with the hub's `Deciders`.
pub fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(overview, connect, disconnect)).routes(routes!(test))
}

/// Get the deciders that can be connected, and the one that is.
#[utoipa::path(get, path = "/v1/decider", tag = "decisions",
    responses((status = 200, body = Snapshot<Overview>)))]
async fn overview(
    State(web): State<Web>,
    Extension(deciders): Extension<Deciders>,
) -> Result<Json<Snapshot<Overview>>, Failed> {
    web.read(move |connection| decisions_asking::overview(connection, &deciders)).await
}

/// Let a small model make decisions, such as in which repository a task belongs. It gets the task's text.
#[utoipa::path(post, path = "/v1/decider", tag = "decisions", request_body = NewConnection,
    responses((status = 204)))]
async fn connect(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(deciders): Extension<Deciders>,
    Body(new, command): Body<NewConnection>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| connect_decider(tx, caller, &deciders, new)).await
}

/// Make no more decisions, and forget the key.
#[utoipa::path(delete, path = "/v1/decider", tag = "decisions", responses((status = 204)))]
async fn disconnect(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| disconnect_decider(tx, caller)).await
}

/// Ask it something simple. The answer has the `problem`, if there is one.
#[utoipa::path(post, path = "/v1/decider/test", tag = "decisions",
    responses((status = 200, body = Snapshot<Overview>)))]
async fn test(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(deciders): Extension<Deciders>,
) -> Result<Json<Snapshot<Overview>>, Failed> {
    caller.require_user()?;
    let option = |name: &str| Choice { name: name.into(), description: None };
    let question = Question {
        text: "The sky is blue.".into(),
        question: "What is the text about?".into(),
        options: vec![option("weather"), option("money")],
    };
    ask(&web.store, &deciders, question).await?;
    web.read(move |connection| decisions_asking::overview(connection, &deciders)).await
}
