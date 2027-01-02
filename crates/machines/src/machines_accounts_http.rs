use std::time::Duration;

use axum::{
    Extension, Json,
    extract::{Path, State},
};
use huxflux_kernel::{Account, AccountId, Error, MachineId, Result};
use huxflux_policy::Caller;
use huxflux_protocol::{SIGN_OUT, SignOut};
use huxflux_web::{Body, Command, Created, Failed, Id, Query, Reply, Snapshot, Web};
use serde::Deserialize;
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::{
    commands::{
        add_account::add_account, remove_account::remove_account, rename_account::rename_account,
        set_default_account::set_default_account,
    },
    machines_accounts::{AccountPlace, DefaultAccount, NamedAccount, accounts, no_account},
    machines_accounts_store,
    machines_live::Live,
};

/// The harness's own command tells its service first.
const SIGNING_OUT: Duration = Duration::from_secs(30);

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new()
        .routes(routes!(list, add))
        .routes(routes!(rename))
        .routes(routes!(remove))
        .routes(routes!(list_defaults, set_default))
}

#[derive(Debug, Deserialize, ToSchema)]
struct NewAccount {
    /// Its `accounts` has to be true on that machine.
    harness: String,
    /// Such as "Work". Leaders of projects see it.
    #[schema(max_length = 100)]
    name: String,
}

#[derive(Debug, Deserialize, ToSchema)]
struct RenameAccount {
    harness: String,
    account: Account,
    #[schema(max_length = 100)]
    name: String,
}

#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct HowToRemove {
    /// Don't sign out first. For a coding agent without a command for it, or a machine that is gone.
    #[serde(default)]
    keep_login: bool,
}

#[derive(Debug, Deserialize, ToSchema)]
struct ChooseDefault {
    machine: MachineId,
    harness: String,
    #[serde(flatten)]
    place: AccountPlace,
    /// `null` to have no choice of its own here.
    account: Option<Account>,
}

/// List the accounts of the coding agents on a machine.
#[utoipa::path(get, path = "/v1/machines/{id}/accounts", tag = "machines", params(("id" = MachineId, Path)),
    responses((status = 200, body = Snapshot<Vec<NamedAccount>>)))]
async fn list(
    State(web): State<Web>,
    Id(id): Id<MachineId>,
) -> Result<Json<Snapshot<Vec<NamedAccount>>>, Failed> {
    web.read(move |connection| accounts(connection, id)).await
}

/// Add an account for a coding agent. Then sign in to it with `/v1/machines/{id}/sign-in`.
#[utoipa::path(post, path = "/v1/machines/{id}/accounts", tag = "machines", params(("id" = MachineId, Path)),
    request_body = NewAccount, responses((status = 200, body = Created<AccountId>)))]
async fn add(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<MachineId>,
    Body(NewAccount { harness, name }, command): Body<NewAccount>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| Ok(Created { id: add_account(tx, caller, id, &harness, &name)? })).await
}

/// Give an account another name. Also the one that was already there.
#[utoipa::path(post, path = "/v1/machines/{id}/accounts/name", tag = "machines",
    params(("id" = MachineId, Path)), request_body = RenameAccount, responses((status = 204)))]
async fn rename(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Id(id): Id<MachineId>,
    Body(RenameAccount { harness, account, name }, command): Body<RenameAccount>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| rename_account(tx, caller, id, (&harness, account), &name)).await
}

/// Sign out of an account that was added, and remove it. Its agents need another one afterwards.
///
/// Fails with `no_sign_out` if the coding agent can't do that by itself. Sign out in its terminal then.
#[utoipa::path(delete, path = "/v1/machines/{id}/accounts/{account}", tag = "machines",
    params(("id" = MachineId, Path), ("account" = AccountId, Path), HowToRemove), responses((status = 204)))]
async fn remove(
    State(web): State<Web>,
    Extension(live): Extension<Live>,
    Extension(caller): Extension<Caller>,
    Path((id, account)): Path<(String, String)>,
    Query(HowToRemove { keep_login }): Query<HowToRemove>,
    command: Command,
) -> Result<Reply, Failed> {
    caller.require_user()?;
    let wrong = |_| Error::invalid("invalid_id", "Not an ID.");
    let (id, account): (MachineId, AccountId) = (id.parse().map_err(wrong)?, account.parse().map_err(wrong)?);
    let known = web.store.read(move |connection| accounts_with(connection, id, account)).await?;
    if !keep_login {
        let content = SignOut { harness: known.harness, account };
        live.ask::<()>(id, SIGN_OUT, &content, SIGNING_OUT).await?;
    }
    web.run(command, move |tx| remove_account(tx, caller, id, account)).await
}

fn accounts_with(
    connection: &rusqlite::Connection,
    machine: MachineId,
    id: AccountId,
) -> Result<NamedAccount> {
    let all = machines_accounts_store::accounts(connection, machine)?;
    all.into_iter().find(|one| one.account == Account::Added(id)).ok_or_else(no_account)
}

/// List which accounts new agents get, where that isn't `first`.
#[utoipa::path(get, path = "/v1/default-accounts", tag = "machines",
    responses((status = 200, body = Snapshot<Vec<DefaultAccount>>)))]
async fn list_defaults(State(web): State<Web>) -> Result<Json<Snapshot<Vec<DefaultAccount>>>, Failed> {
    web.read(machines_accounts_store::defaults).await
}

/// Choose which account new agents get, everywhere on a machine or in one project or repository.
#[utoipa::path(put, path = "/v1/default-accounts", tag = "machines", request_body = ChooseDefault,
    responses((status = 204)))]
async fn set_default(
    State(web): State<Web>,
    Extension(caller): Extension<Caller>,
    Body(ChooseDefault { machine, harness, place, account }, command): Body<ChooseDefault>,
) -> Result<Reply, Failed> {
    web.run(command, move |tx| set_default_account(tx, caller, (machine, &harness), place, account)).await
}
