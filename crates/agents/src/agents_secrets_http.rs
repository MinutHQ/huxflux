use axum::{Extension, Json, extract::State};
use huxflux_kernel::{CredentialId, RequestId};
use huxflux_policy::Caller;
use huxflux_sandboxes::Kinds;
use huxflux_web::{Command, Failed, Id, Private, Reply, Snapshot, Web};
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    agents_secrets::SecretAnswer,
    agents_secrets_queries::{OpenSecretRequest, open_requests},
    commands::{answer_secret::answer_secret, delete_credential::delete_credential},
};

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(list_secret_requests))
        .routes(routes!(answer_secret_request))
        .routes(routes!(remove))
}

/// List the passwords and keys that agents ask for.
#[utoipa::path(get, path = "/v1/secret-requests", tag = "agents",
    responses((status = 200, body = Snapshot<Vec<OpenSecretRequest>>)))]
async fn list_secret_requests(
    State(web): State<Web>,
    Extension(kinds): Extension<Kinds>,
) -> Result<Json<Snapshot<Vec<OpenSecretRequest>>>, Failed> {
    web.read(move |connection| open_requests(connection, &kinds)).await
}

/// Give an agent what it asks for, or say no. This is the only place for the secret: never send it in a message.
#[utoipa::path(post, path = "/v1/secret-requests/{id}/answer", tag = "agents",
    params(("id" = RequestId, Path)), request_body = SecretAnswer, responses((status = 204)))]
async fn answer_secret_request(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Extension(kinds): Extension<Kinds>,
    Id(id): Id<RequestId>,
    Private(answer, command): Private<SecretAnswer>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| answer_secret(tx, caller, &kinds, id, answer)).await
}

/// Delete a credential, also from every profile. Nobody can use it from this moment on.
///
/// If agents' programs could read it, change it at the service too.
#[utoipa::path(delete, path = "/v1/credentials/{id}", tag = "access", params(("id" = CredentialId, Path)),
    responses((status = 204)))]
async fn remove(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<CredentialId>,
    command: Command,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| delete_credential(tx, caller, id)).await
}
