use axum::{Extension, Json, extract::State};
use huxflux_kernel::{CredentialId, Error};
use huxflux_policy::Caller;
use huxflux_web::{Body, Created, Failed, Id, Private, Reply, Snapshot, Web};
use serde::Deserialize;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    commands::{
        create_credential::{create_credential, update_credential},
        give_credential::take_back_credential,
    },
    profiles_credentials::{CredentialUse, NewCredential},
    profiles_queries::credential_uses,
};

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(list_credentials, add_credential))
        .routes(routes!(change_credential))
        .routes(routes!(take_back))
}

/// List your credentials for services and where they are used, without their secrets.
#[utoipa::path(get, path = "/v1/credentials", tag = "access",
    responses((status = 200, body = Snapshot<Vec<CredentialUse>>)))]
async fn list_credentials(State(web): State<Web>) -> Result<Json<Snapshot<Vec<CredentialUse>>>, Failed> {
    web.read(credential_uses).await
}

/// Add a credential. Agents use it once it is in their profile, and never see it.
#[utoipa::path(post, path = "/v1/credentials", tag = "access", request_body = NewCredential,
    responses((status = 200, body = Created<CredentialId>)))]
async fn add_credential(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Private(new, command): Private<NewCredential>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| Ok(Created { id: create_credential(tx, caller, new)? })).await
}

/// Change a credential. Without `secret`, the old one stays.
#[utoipa::path(put, path = "/v1/credentials/{id}", tag = "access", params(("id" = CredentialId, Path)),
    request_body = NewCredential, responses((status = 204)))]
async fn change_credential(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<CredentialId>,
    Private(new, command): Private<NewCredential>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| update_credential(tx, caller, id, new)).await
}

#[derive(Deserialize, ToSchema)]
struct TakeBack {
    /// One of `given_to`.
    from: String,
}

/// Take a credential back from those who got it apart from their profile.
#[utoipa::path(post, path = "/v1/credentials/{id}/take-back", tag = "access",
    params(("id" = CredentialId, Path)), request_body = TakeBack, responses((status = 204)))]
async fn take_back(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<CredentialId>,
    Body(TakeBack { from }, command): Body<TakeBack>,
) -> Result<Reply, Failed> {
    let from = from.parse().map_err(|error| Error::invalid("invalid_id", format!("{error}")))?;
    web.run(command, move |tx| take_back_credential(tx, caller, id, from)).await
}
