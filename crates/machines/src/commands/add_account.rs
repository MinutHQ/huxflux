use huxflux_kernel::{Account, AccountId, Error, MachineId, Result};
use huxflux_policy::Caller;
use huxflux_store::{NewEvent, Tx};

use crate::{
    commands::rename_account::check_free_name,
    machines_accounts::{NamedAccount, no_machine},
    machines_accounts_store,
    machines_events::MachineEvent,
    machines_store,
};

/// It has no login until the user signs in to it, in a terminal on that machine.
pub fn add_account(
    tx: &mut Tx<'_>,
    caller: Caller,
    machine: MachineId,
    harness: &str,
    name: &str,
) -> Result<AccountId> {
    caller.require_user()?;
    let known = machines_store::machine_with_id(tx.connection(), machine)?.ok_or_else(no_machine)?;
    let known = known.harnesses.into_iter().find(|one| one.name == harness && one.installed);
    let known = known.ok_or_else(|| {
        Error::conflict("harness_missing", "This coding agent is not installed on that machine.")
    })?;
    if !known.accounts {
        let text = format!("{} can only have one account on this machine.", known.title);
        return Err(Error::conflict("accounts_unsupported", text));
    }
    let id = AccountId::generate();
    let account = Account::Added(id);
    let name = check_free_name(tx.connection(), machine, (harness, account), name)?;
    let named = NamedAccount { harness: harness.into(), account, name };
    machines_accounts_store::save(tx.connection(), machine, &named)?;
    publish(tx, caller, machine)?;
    Ok(id)
}

pub(crate) fn publish(tx: &mut Tx<'_>, caller: Caller, machine: MachineId) -> Result<()> {
    let (subject, by) = (format!("machine:{machine}"), Some(caller.name()));
    tx.publish(NewEvent::new(subject, by, &MachineEvent::AccountsChanged {})?)
}
