use axum::{Extension, Json, extract::State};
use huxflux_kernel::CredentialId;
use huxflux_policy::Caller;
use huxflux_web::{Command, Created, Failed, Id, Private, Reply, Snapshot, Web};
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    commands::{
        create_credential::{create_credential, update_credential},
        remove_credential::remove_credential,
    },
    profiles_credentials::{Credential, NewCredential},
    profiles_credentials_store,
};

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(list_credentials, add_credential))
        .routes(routes!(change_credential, delete_credential))
}

/// List your credentials for services, without their secrets.
#[utoipa::path(get, path = "/v1/credentials", tag = "access",
    responses((status = 200, body = Snapshot<Vec<Credential>>)))]
async fn list_credentials(State(web): State<Web>) -> Result<Json<Snapshot<Vec<Credential>>>, Failed> {
    web.read(profiles_credentials_store::credentials).await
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

/// Delete a credential that no profile has.
#[utoipa::path(delete, path = "/v1/credentials/{id}", tag = "access", params(("id" = CredentialId, Path)),
    responses((status = 204)))]
async fn delete_credential(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<CredentialId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| remove_credential(tx, caller, id)).await
}
