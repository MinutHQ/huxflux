use huxflux_kernel::{Account, Error, MachineId, Result, check_name};
use huxflux_policy::Caller;
use huxflux_store::Tx;
use rusqlite::Connection;

use crate::{
    commands::add_account::publish,
    machines_accounts::{NamedAccount, accounts_of, no_account, no_machine},
    machines_accounts_store, machines_store,
};

pub fn rename_account(
    tx: &mut Tx<'_>,
    caller: Caller,
    machine: MachineId,
    (harness, account): (&str, Account),
    name: &str,
) -> Result<()> {
    caller.require_user()?;
    let known = machines_store::machine_with_id(tx.connection(), machine)?.ok_or_else(no_machine)?;
    let is_known = known.harnesses.iter().any(|one| one.name == harness);
    if !is_known || !accounts_of(tx.connection(), machine, harness)?.iter().any(|one| one.account == account)
    {
        return Err(no_account());
    }
    let name = check_free_name(tx.connection(), machine, (harness, account), name)?;
    let named = NamedAccount { harness: harness.into(), account, name };
    machines_accounts_store::save(tx.connection(), machine, &named)?;
    publish(tx, caller, machine)
}

/// Leaders of projects choose by name, so each harness has every name only once.
pub(crate) fn check_free_name(
    connection: &Connection,
    machine: MachineId,
    (harness, account): (&str, Account),
    name: &str,
) -> Result<String> {
    let name = check_name(name)?;
    let others = accounts_of(connection, machine, harness)?.into_iter().filter(|one| one.account != account);
    if others.into_iter().any(|one| one.name.to_lowercase() == name.to_lowercase()) {
        return Err(Error::conflict("name_taken", "Another account of this coding agent has this name."));
    }
    Ok(name.to_owned())
}
