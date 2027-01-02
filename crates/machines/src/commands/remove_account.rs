use huxflux_kernel::{Account, AccountId, MachineId, Result};
use huxflux_policy::Caller;
use huxflux_store::Tx;

use crate::{commands::add_account::publish, machines_accounts::no_account, machines_accounts_store};

/// Huxflux forgets it. Its agents then need another one. Signing out is up to the harness, before this.
pub fn remove_account(tx: &mut Tx<'_>, caller: Caller, machine: MachineId, id: AccountId) -> Result<()> {
    caller.require_user()?;
    if !machines_accounts_store::remove(tx.connection(), machine, Account::Added(id))? {
        return Err(no_account());
    }
    publish(tx, caller, machine)
}
