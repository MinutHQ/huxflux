//! Comments on artifacts whose home is another server. This hub only passes them on, because
//! only it has the token.

use axum::{
    Extension, Json,
    extract::Path,
    http::{HeaderMap, StatusCode},
};
use huxflux_commonartifacts::{CommentChange, CommentInfo, Description, NewComment, Page};
use huxflux_kernel::{ArtifactId, Error, Result};
use huxflux_web::{Body, Failed, Query, Web};
use reqwest::Method;
use serde::{
    Deserialize, Serialize,
    de::{DeserializeOwned, IgnoredAny},
};
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    exchange_model::no_home,
    exchange_remote::{Extra, For},
    exchange_servers::Exchange,
};

const NOTHING: Option<&()> = None;

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(comments, comment)).routes(routes!(change_comment, remove_comment))
}

impl Exchange {
    /// Only for the user.
    async fn pass_on<T: DeserializeOwned>(
        &self,
        id: ArtifactId,
        method: Method,
        path: &[&str],
        content: Option<&(impl Serialize + Sync)>,
        extra: Extra,
    ) -> Result<Json<T>, Failed> {
        let link = self.link(id).await?.ok_or_else(no_home)?;
        let (server, remote) = self.remote(link.server).await.map_err(Error::from)?;
        server.needs(Description::COMMENTS)?;
        let path = [&["artifacts", link.remote.as_str()], path].concat();
        let answer = remote.send(method, &path, &For::Person, content, extra).await;
        Ok(Json(answer.map_err(Error::from)?))
    }
}

/// So that a lost answer adds nothing twice.
fn keyed(headers: &HeaderMap) -> Result<Extra, Failed> {
    let key = headers.get("idempotency-key").and_then(|key| key.to_str().ok()).map(ToOwned::to_owned);
    let missing = || Error::invalid("invalid_key", "Send an Idempotency-Key.");
    Ok(Extra { key: Some(key.ok_or_else(missing)?), ..Extra::default() })
}

type One = Path<ArtifactId>;
type Two = Path<(ArtifactId, String)>;

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct Part {
    /// `next` of an earlier answer.
    cursor: Option<String>,
}

/// List the comments at the artifact's home.
#[utoipa::path(get, path = "/v1/artifacts/{id}/home/comments", tag = "artifact servers",
    params(("id" = ArtifactId, Path), Part), responses((status = 200, body = Page<CommentInfo>)))]
async fn comments(
    Extension(exchange): Extension<Exchange>,
    Path(id): One,
    Query(Part { cursor }): Query<Part>,
) -> Result<Json<Page<CommentInfo>>, Failed> {
    let query = cursor.map(|cursor| ("cursor", cursor)).into_iter().collect();
    exchange.pass_on(id, Method::GET, &["comments"], NOTHING, Extra { query, ..Extra::default() }).await
}

/// Comment at the artifact's home, where others see it. Needs an `Idempotency-Key`.
#[utoipa::path(post, path = "/v1/artifacts/{id}/home/comments", tag = "artifact servers",
    params(("id" = ArtifactId, Path)), request_body = NewComment, responses((status = 200, body = CommentInfo)))]
async fn comment(
    Extension(exchange): Extension<Exchange>,
    Path(id): One,
    headers: HeaderMap,
    Body(new, _): Body<NewComment>,
) -> Result<Json<CommentInfo>, Failed> {
    exchange.pass_on(id, Method::POST, &["comments"], Some(&new), keyed(&headers)?).await
}

/// Change or resolve a comment at the artifact's home.
#[utoipa::path(patch, path = "/v1/artifacts/{id}/home/comments/{comment}", tag = "artifact servers",
    params(("id" = ArtifactId, Path), ("comment" = String, Path)), request_body = CommentChange,
    responses((status = 200, body = CommentInfo)))]
async fn change_comment(
    Extension(exchange): Extension<Exchange>,
    Path((id, comment)): Two,
    Body(change, _): Body<CommentChange>,
) -> Result<Json<CommentInfo>, Failed> {
    let path = ["comments", comment.as_str()];
    exchange.pass_on(id, Method::PATCH, &path, Some(&change), Extra::default()).await
}

/// Delete a comment at the artifact's home.
#[utoipa::path(delete, path = "/v1/artifacts/{id}/home/comments/{comment}", tag = "artifact servers",
    params(("id" = ArtifactId, Path), ("comment" = String, Path)), responses((status = 204)))]
async fn remove_comment(
    Extension(exchange): Extension<Exchange>,
    Path((id, comment)): Two,
) -> Result<StatusCode, Failed> {
    let path = ["comments", comment.as_str()];
    let Json(IgnoredAny) = exchange.pass_on(id, Method::DELETE, &path, NOTHING, Extra::default()).await?;
    Ok(StatusCode::NO_CONTENT)
}
