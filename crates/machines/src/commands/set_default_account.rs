use huxflux_kernel::{Account, Error, MachineId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{
    commands::add_account::publish,
    machines_accounts::{AccountPlace, accounts_of, no_account, no_machine},
    machines_accounts_store, machines_store,
};

/// What new agents get there. Agents keep what they have. Without an account, this place has no choice of its own.
pub fn set_default_account(
    tx: &mut Tx<'_>,
    caller: Caller,
    (machine, harness): (MachineId, &str),
    place: AccountPlace,
    account: Option<Account>,
) -> Result<()> {
    caller.require_user()?;
    if place.project.is_some() && place.repository.is_some() {
        return Err(Error::invalid("one_place", "Choose for a project or for a repository, not for both."));
    }
    machines_store::machine_with_id(tx.connection(), machine)?.ok_or_else(no_machine)?;
    if let Some(account) = account
        && !accounts_of(tx.connection(), machine, harness)?.iter().any(|one| one.account == account)
    {
        return Err(no_account());
    }
    let key = place.keys().swap_remove(0);
    machines_accounts_store::save_default(tx.connection(), (machine, harness), &key, account)?;
    publish(tx, caller, machine)
}
