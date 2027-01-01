//! Which account of a harness an agent gets. Leaders and outside agents choose only among those that the user
//! allowed, and see nothing of one but its name.

use huxflux_kernel::{Account, AgentId, Error, MachineId, ProjectId, Result};
use huxflux_machines::{AccountPlace, NamedAccount, accounts_of, default_account};
use huxflux_policy::Caller;
use huxflux_store::Tx;
use rusqlite::Connection;

use crate::{
    agents_choices::Choices,
    agents_model::{NewAgent, agent_not_found},
    agents_offers::choices_in,
    agents_seat::Seat,
    agents_store,
};

/// Of one harness on one machine, for whoever chooses for a worker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Allowed {
    pub(crate) accounts: Vec<NamedAccount>,
    /// What a worker gets if nobody names one. Missing if the user allows none that is there.
    pub(crate) usual: Option<Account>,
}

/// The account of the first of `like` with this harness is the usual one: the worker's own, or else its leader's.
pub(crate) fn allowed(
    connection: &Connection,
    (machine, harness): (MachineId, &str),
    project: Option<ProjectId>,
    choices: &Choices,
    like: &[Seat],
) -> Result<Allowed> {
    let own = like.iter().find(|seat| seat.harness == harness);
    let usual = match own {
        Some(seat) => seat.account,
        None => default_account(connection, machine, harness, AccountPlace { project, repository: None })?,
    };
    let all = accounts_of(connection, machine, harness)?;
    Ok(among(all, usual, choices.accounts(harness)))
}

fn among(all: Vec<NamedAccount>, usual: Account, chosen: Option<&[Account]>) -> Allowed {
    let is_allowed = |account| chosen.map_or(account == usual, |chosen| chosen.contains(&account));
    let accounts: Vec<_> = all.into_iter().filter(|one| is_allowed(one.account)).collect();
    let has_usual = accounts.iter().any(|one| one.account == usual);
    let usual = if has_usual { Some(usual) } else { accounts.first().map(|one| one.account) };
    Allowed { accounts, usual }
}

impl Allowed {
    pub(crate) fn named(&self, name: &str) -> Result<Account> {
        let wanted = name.trim().to_lowercase();
        let found = self.accounts.iter().find(|one| one.name.to_lowercase() == wanted);
        found.map(|one| one.account).ok_or_else(|| {
            let names = self.names().join(", ");
            let text =
                format!("You can't use an account \"{name}\" for this coding agent. You can use: {names}.");
            Error::conflict("account_not_allowed", text)
        })
    }

    pub(crate) fn names(&self) -> Vec<&str> {
        self.accounts.iter().map(|one| one.name.as_str()).collect()
    }
}

/// For a new agent, before anyone checks whether the caller may choose the rest.
pub(crate) fn account_for(
    tx: &Tx<'_>,
    caller: Caller,
    project: Option<ProjectId>,
    new: &NewAgent,
) -> Result<Account> {
    let connection = tx.connection();
    let place = (new.machine, new.harness.as_str());
    match caller {
        Caller::User | Caller::Outside(_) => {
            let Some(account) = new.account else {
                let here = AccountPlace { project, repository: new.repository };
                return default_account(connection, new.machine, &new.harness, here);
            };
            caller.require_user()?;
            let all = accounts_of(connection, new.machine, &new.harness)?;
            let found = all.into_iter().any(|one| one.account == account);
            let missing = || Error::not_found("account_not_found", "There is no such account.");
            found.then_some(account).ok_or_else(missing)
        }
        Caller::Agent(subject) => {
            let choices = choices_in(connection, project)?;
            let like = seat_on(connection, subject.agent, new.machine)?;
            let allowed = allowed(connection, place, project, &choices, like.as_slice())?;
            let wanted = new.account.or(allowed.usual);
            let is_allowed = |account: &Account| allowed.accounts.iter().any(|one| one.account == *account);
            wanted.filter(is_allowed).ok_or_else(not_allowed)
        }
    }
}

/// Accounts belong to a machine, so what an agent has on another one says nothing here.
pub(crate) fn seat_on(connection: &Connection, agent: AgentId, machine: MachineId) -> Result<Option<Seat>> {
    let agent = agents_store::agent(connection, agent)?.ok_or_else(agent_not_found)?;
    Ok((agent.machine == machine).then(|| agent.seat()))
}

pub(crate) fn not_allowed() -> Error {
    let text = "The user doesn't allow this account here. Leave it out, or ask them.";
    Error::conflict("account_not_allowed", text)
}

#[cfg(test)]
mod tests {
    use huxflux_kernel::AccountId;

    use super::*;

    #[test]
    fn a_leader_gets_only_its_own_account_unless_the_user_allows_more() {
        let (work, other) = (Account::Added(AccountId::generate()), Account::Added(AccountId::generate()));
        let named = |account, name: &str| NamedAccount { harness: "a".into(), account, name: name.into() };
        let all = vec![named(Account::First, "Main"), named(work, "Work"), named(other, "Other")];
        let cases = [
            (work, None, vec!["Work"], Some(work)),
            (work, Some(vec![Account::First, work]), vec!["Main", "Work"], Some(work)),
            (work, Some(vec![other]), vec!["Other"], Some(other)),
            (work, Some(vec![Account::Added(AccountId::generate())]), vec![], None),
        ];
        for (usual, chosen, names, expected) in cases {
            let allowed = among(all.clone(), usual, chosen.as_deref());
            assert_eq!((allowed.names(), allowed.usual), (names, expected));
        }
        let allowed = among(all, work, None);
        assert_eq!(allowed.named(" work").unwrap(), work);
        let refused = allowed.named("Other").unwrap_err();
        assert!(refused.code() == "account_not_allowed" && !refused.message().contains("Main"));
    }
}
