use axum::{Extension, Json, extract::State};
use huxflux_kernel::{Error, LinkId};
use huxflux_policy::Caller;
use huxflux_web::{Body, Command, Created, Failed, Id, Reply, Snapshot, Web};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    commands::{add_bots::add_bots, agree::agree, end_link::end_link},
    links_desk::Links,
    links_model::{BotChoice, LinkProposal, Linked, OfferedBot},
    links_queries::linked,
};

/// They need `require_client`, and an `Extension` with the `Links`.
pub fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(list, add))
        .routes(routes!(start_sign_in))
        .routes(routes!(finish_sign_in))
        .routes(routes!(end))
        .routes(routes!(offers, let_in))
}

/// List the systems that the user has linked.
#[utoipa::path(get, path = "/v1/links", tag = "links",
    responses((status = 200, body = Snapshot<Vec<Linked>>)))]
async fn list(
    State(web): State<Web>,
    Extension(links): Extension<Links>,
) -> Result<Json<Snapshot<Vec<Linked>>>, Failed> {
    let address = links.address().await?;
    web.read(move |connection| linked(connection, address.as_deref())).await
}

#[derive(Deserialize, ToSchema)]
#[schema(as = NewLinkSignIn)]
struct NewSignIn {
    /// Such as `agents.example.com`.
    url: String,
    /// `http://127.0.0.1:{port}/links`, where the app listens on the computer of the user.
    redirect_uri: String,
}

#[derive(Serialize, ToSchema)]
#[schema(as = LinkSignIn)]
struct SignIn {
    /// Open it in the user's browser.
    address: String,
}

/// Start to sign in to another system, to link it.
#[utoipa::path(post, path = "/v1/links/sign-in", tag = "links", request_body = NewSignIn,
    responses((status = 200, body = SignIn)))]
async fn start_sign_in(
    Extension(links): Extension<Links>,
    Extension(caller): Extension<Caller>,
    Body(NewSignIn { url, redirect_uri }, _): Body<NewSignIn>,
) -> Result<Json<SignIn>, Failed> {
    caller.require_user()?;
    Ok(Json(SignIn { address: links.start_sign_in(&url, redirect_uri).await.map_err(Error::from)? }))
}

#[derive(Deserialize, ToSchema)]
#[schema(as = LinkSignedIn)]
struct SignedIn {
    /// The whole address that the browser came back to.
    address: String,
}

/// Finish signing in. Nothing is linked yet: show the user the answer, and then use `POST /v1/links`.
#[utoipa::path(post, path = "/v1/links/sign-in/finish", tag = "links", request_body = SignedIn,
    responses((status = 200, body = LinkProposal)))]
async fn finish_sign_in(
    Extension(links): Extension<Links>,
    Extension(caller): Extension<Caller>,
    Body(SignedIn { address }, _): Body<SignedIn>,
) -> Result<Json<LinkProposal>, Failed> {
    caller.require_user()?;
    Ok(Json(links.finish_sign_in(&address).await.map_err(Error::from)?))
}

#[derive(Deserialize, ToSchema)]
#[schema(as = NewSystemLink)]
#[serde(deny_unknown_fields)]
struct NewLink {
    /// The `id` of what the user saw.
    proposal: String,
    bots: Vec<BotChoice>,
}

/// Link a system, after the user has agreed to both directions.
///
/// The chosen bots get keys for this hub, and the hub can write to them.
#[utoipa::path(post, path = "/v1/links", tag = "links", request_body = NewLink,
    responses((status = 200, body = Created<LinkId>)))]
async fn add(
    State(web): State<Web>,
    Extension(links): Extension<Links>,
    Extension(caller): Extension<Caller>,
    Body(NewLink { proposal, bots }, command): Body<NewLink>,
) -> Result<Reply, Failed> {
    caller.require_user()?;
    let ready = links.proposed(&proposal).await?;
    let codes: Vec<_> = bots.iter().map(|bot| &*bot.code).collect();
    let pictures = links.pictures(&ready.url, &ready.bots, &codes).await;
    let files = links.files.clone();
    web.run(command, move |tx| Ok(Created { id: agree(tx, caller, &files, &ready, bots, &pictures)? })).await
}

/// End a link. The keys of its bots stop working at once, and the other system is told.
///
/// Work that the bots started goes on, and what they wrote stays.
#[utoipa::path(delete, path = "/v1/links/{id}", tag = "links", params(("id" = LinkId, Path)),
    responses((status = 204)))]
async fn end(
    State(web): State<Web>,
    Extension(links): Extension<Links>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<LinkId>,
    command: Command,
) -> Result<Reply, Failed> {
    caller.require_user()?;
    let ending = links.ending(id).await;
    let done = web.run(command, move |tx| end_link(tx, Some(caller), id)).await;
    if let Some(ending) = ending.filter(|_| done.is_ok()) {
        web.tasks.spawn(ending);
    }
    done
}

/// List the bots that a linked system offers and that don't work here yet.
#[utoipa::path(get, path = "/v1/links/{id}/bots", tag = "links", params(("id" = LinkId, Path)),
    responses((status = 200, body = Vec<OfferedBot>)))]
async fn offers(
    Extension(links): Extension<Links>,
    Id(id): Id<LinkId>,
) -> Result<Json<Vec<OfferedBot>>, Failed> {
    Ok(Json(links.offers(id).await.map_err(Error::from)?))
}

#[derive(Deserialize, ToSchema)]
#[serde(deny_unknown_fields)]
struct MoreBots {
    bots: Vec<BotChoice>,
}

/// Let more bots of a linked system in. To take one out, remove its connection.
#[utoipa::path(post, path = "/v1/links/{id}/bots", tag = "links", params(("id" = LinkId, Path)),
    request_body = MoreBots, responses((status = 204)))]
async fn let_in(
    State(web): State<Web>,
    Extension(links): Extension<Links>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<LinkId>,
    Body(MoreBots { bots }, command): Body<MoreBots>,
) -> Result<Reply, Failed> {
    caller.require_user()?;
    let listed = links.listed(id).await.map_err(Error::from)?;
    let url = links.there(id, None).await.map_err(Error::from)?.url;
    let codes: Vec<_> = bots.iter().map(|bot| &*bot.code).collect();
    let pictures = links.pictures(&url, &listed, &codes).await;
    let files = links.files.clone();
    web.run(command, move |tx| add_bots(tx, caller, &files, id, (&listed, &pictures), bots)).await
}
