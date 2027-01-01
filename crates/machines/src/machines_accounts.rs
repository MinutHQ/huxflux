//! Several logins of one harness on a machine. The hub knows their names, and nothing of what is in them.

use huxflux_kernel::{Account, Error, MachineId, ProjectId, RepositoryId, Result};
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::{machines_accounts_store, machines_store};

/// What the login that was already there is called until the user renames it.
pub(crate) const FIRST_NAME: &str = "Main";

/// A login of a coding agent on a machine.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct NamedAccount {
    pub harness: String,
    pub account: Account,
    /// As the user calls it, such as "Work". The hub doesn't know who is signed in.
    pub name: String,
}

/// The account that new agents get. One for a project goes before one for a repository, and that before the one for
/// everything else. Without any, it is `first`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct DefaultAccount {
    pub machine: MachineId,
    pub harness: String,
    #[serde(flatten)]
    pub place: AccountPlace,
    pub account: Account,
}

/// At most one of them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub struct AccountPlace {
    pub repository: Option<RepositoryId>,
    pub project: Option<ProjectId>,
}

impl AccountPlace {
    /// What decides here, most important first.
    pub(crate) fn keys(self) -> Vec<String> {
        let project = self.project.map(|id| id.to_string());
        let repository = self.repository.map(|id| id.to_string());
        project.into_iter().chain(repository).chain([String::new()]).collect()
    }
}

/// Of every installed harness on the machine, with the one that was already there first.
pub fn accounts(connection: &Connection, machine: MachineId) -> Result<Vec<NamedAccount>> {
    let known = machines_store::machine_with_id(connection, machine)?.ok_or_else(no_machine)?;
    let named = machines_accounts_store::accounts(connection, machine)?;
    let mut all = Vec::new();
    for harness in known.harnesses.into_iter().filter(|harness| harness.installed) {
        let (first, added): (Vec<_>, Vec<_>) = named
            .iter()
            .filter(|one| one.harness == harness.name)
            .cloned()
            .partition(|one| one.account == Account::First);
        let unnamed = || NamedAccount {
            harness: harness.name.clone(),
            account: Account::First,
            name: FIRST_NAME.into(),
        };
        all.push(first.into_iter().next().unwrap_or_else(unnamed));
        // A machine that was updated to less than that keeps them, but can't use them.
        all.extend(added.into_iter().filter(|_| harness.accounts));
    }
    Ok(all)
}

/// Those of one harness, also if the machine hasn't said that it is installed.
pub fn accounts_of(connection: &Connection, machine: MachineId, harness: &str) -> Result<Vec<NamedAccount>> {
    let mut all = machines_accounts_store::accounts(connection, machine)?;
    all.retain(|one| one.harness == harness);
    if !all.iter().any(|one| one.account == Account::First) {
        let name = FIRST_NAME.into();
        all.insert(0, NamedAccount { harness: harness.into(), account: Account::First, name });
    }
    all.sort_by_key(|one| one.account);
    Ok(all)
}

/// As the user calls it. Missing if it was removed.
pub fn account_name(
    connection: &Connection,
    machine: MachineId,
    harness: &str,
    account: Account,
) -> Result<Option<String>> {
    let all = accounts_of(connection, machine, harness)?.into_iter();
    Ok(all.into_iter().find(|one| one.account == account).map(|one| one.name))
}

/// Never another one in its place.
pub fn check_account(
    connection: &Connection,
    machine: MachineId,
    harness: &str,
    account: Account,
) -> Result<()> {
    if account == Account::First || account_name(connection, machine, harness, account)?.is_some() {
        return Ok(());
    }
    let text = "The account of this agent isn't on its machine any more. Choose another one.";
    Err(Error::conflict("account_removed", text))
}

/// What a new agent gets if nobody chooses.
pub fn default_account(
    connection: &Connection,
    machine: MachineId,
    harness: &str,
    place: AccountPlace,
) -> Result<Account> {
    for key in place.keys() {
        if let Some(account) = machines_accounts_store::default(connection, (machine, harness), &key)? {
            return Ok(account);
        }
    }
    Ok(Account::First)
}

pub(crate) fn no_machine() -> Error {
    Error::not_found("machine_not_found", "There is no such machine.")
}

pub(crate) fn no_account() -> Error {
    Error::not_found("account_not_found", "There is no such account.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_decides_before_a_repository() {
        let (project, repository) = (ProjectId::generate(), RepositoryId::generate());
        let both = AccountPlace { project: Some(project), repository: Some(repository) };
        assert_eq!(both.keys(), [project.to_string(), repository.to_string(), String::new()]);
        assert_eq!(AccountPlace::default().keys(), [""]);
    }
}
