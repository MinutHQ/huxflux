use axum::{Extension, Json, extract::State};
use huxflux_policy::Caller;
use huxflux_web::{Body, Failed, Reply, Snapshot, Web};
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{commands::set_pull_news::set_pull_news, pulls_news::PullNews, pulls_queries};

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(get_news, change_news))
}

/// Get which news about their pull requests agents get by themselves.
#[utoipa::path(get, path = "/v1/pull-news", tag = "pulls", responses((status = 200, body = Snapshot<PullNews>)))]
async fn get_news(State(web): State<Web>) -> Result<Json<Snapshot<PullNews>>, Failed> {
    web.read(pulls_queries::pull_news).await
}

/// Choose which news about their pull requests agents get by themselves. What you leave out is on.
///
/// What comes while it is off stays in the `held` of the pull request, and you can pass it on.
#[utoipa::path(post, path = "/v1/pull-news", tag = "pulls", request_body = PullNews, responses((status = 204)))]
async fn change_news(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(new, command): Body<PullNews>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| set_pull_news(tx, caller, new)).await
}
