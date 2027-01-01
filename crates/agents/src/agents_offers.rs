//! What a leader can choose now: allowed, installed on the machine, and not at its usage limit.

use std::collections::BTreeMap;

use huxflux_kernel::{Account, AgentId, Error, MachineId, ProjectId, Result, check_setting};
use huxflux_machines::{NamedAccount, machines};
use huxflux_store::Tx;
use huxflux_tools::role;
use jiff::Timestamp;
use rusqlite::Connection;
use serde_json::Value;

use crate::{
    agents_accounts::{Allowed, allowed, not_allowed},
    agents_choices::{Choice, Choices, EFFORT, MODEL, Wanted, listed},
    agents_choices_store,
    agents_harness_store::offered_to_others,
    agents_model::agent_not_found,
    agents_seat::Seat,
    agents_store, agents_usage_store,
};

/// As the user set them for everything, or for one project.
pub fn choices(connection: &Connection, project: Option<ProjectId>) -> Result<Choices> {
    Ok(agents_choices_store::choices(connection, project)?.unwrap_or_default())
}

/// What applies in the project.
pub fn choices_in(connection: &Connection, project: Option<ProjectId>) -> Result<Choices> {
    let general = choices(connection, None)?;
    match project {
        Some(_) => Ok(choices(connection, project)?.or(general)),
        None => Ok(general),
    }
}

/// What a new worker of this leader gets. It can still be refused when the worker is started.
pub fn choice_for(connection: &Connection, leader: AgentId, wanted: Wanted) -> Result<Choice> {
    let own = agents_store::agent(connection, leader)?.ok_or_else(agent_not_found)?;
    let default = choices_in(connection, role(connection, leader)?.1)?.default;
    let before =
        default.unwrap_or(Choice { harness: own.harness.clone(), account: None, model: None, effort: None });
    let name = wanted.account.clone();
    let choice = wanted.complete(&before, None);
    let project = role(connection, leader)?.1;
    with_account(connection, (own.machine, project), &[own.seat()], choice, name.as_deref())
}

/// For a choice that is only proposed. By the time it is made, a usage limit can be over.
/// With the account that a leader named, if it may use that one.
pub(crate) fn with_account(
    connection: &Connection,
    (machine, project): (MachineId, Option<ProjectId>),
    like: &[Seat],
    choice: Choice,
    name: Option<&str>,
) -> Result<Choice> {
    let Some(name) = name else { return Ok(choice) };
    let choices = choices_in(connection, project)?;
    let allowed = allowed(connection, (machine, &choice.harness), project, &choices, like)?;
    Ok(Choice { account: Some(allowed.named(name)?), ..choice })
}

/// What a worker gets with this harness if its leader named no account.
pub(crate) fn usual_account(
    connection: &Connection,
    (machine, project): (MachineId, Option<ProjectId>),
    like: &[Seat],
    harness: &str,
) -> Result<Account> {
    let choices = choices_in(connection, project)?;
    allowed(connection, (machine, harness), project, &choices, like)?.usual.ok_or_else(not_allowed)
}

pub fn check_planned(tx: &Tx<'_>, leader: AgentId, choice: &Choice) -> Result<()> {
    let own = agents_store::agent(tx.connection(), leader)?.ok_or_else(agent_not_found)?;
    let project = role(tx.connection(), leader)?.1;
    Place::new(tx, (own.machine, project), &[own.seat()], None)?.check(choice, false)
}

/// One line for each harness, for the leader.
pub fn offers(tx: &Tx<'_>, leader: AgentId) -> Result<String> {
    let own = agents_store::agent(tx.connection(), leader)?.ok_or_else(agent_not_found)?;
    let place = (own.machine, role(tx.connection(), leader)?.1);
    Ok(Place::new(tx, place, &[own.seat()], None)?.listed())
}

pub(crate) struct Place {
    choices: Choices,
    /// Missing if the machine hasn't said yet what it has.
    installed: Option<Vec<String>>,
    offered: BTreeMap<String, Value>,
    /// Until when, if the harness said so.
    accounts: BTreeMap<String, Allowed>,
    /// What nobody chose now, so nobody has to allow it.
    kept: Option<Seat>,
    at_limit: BTreeMap<Seat, Option<i64>>,
}

impl Place {
    /// The usual account is the one of the first of `like` with the same harness.
    pub(crate) fn new(
        tx: &Tx<'_>,
        (machine, project): (MachineId, Option<ProjectId>),
        like: &[Seat],
        kept: Option<Seat>,
    ) -> Result<Self> {
        let connection = tx.connection();
        let known = machines(connection)?.into_iter().find(|known| known.id == machine);
        let known = known.map(|known| known.harnesses).filter(|all| !all.is_empty());
        let installed: Option<Vec<String>> =
            known.map(|all| all.into_iter().filter(|one| one.installed).map(|one| one.name).collect());
        let choices = choices_in(connection, project)?;
        let named = choices.allowed.iter().flatten().map(|one| &one.harness);
        let (mut offered, mut accounts) = (BTreeMap::new(), BTreeMap::new());
        for harness in installed.iter().flatten().chain(named) {
            if let Some(settings) = offered_to_others(connection, machine, harness)? {
                offered.insert(harness.clone(), settings);
            }
            let allowed = allowed(connection, (machine, harness), project, &choices, like)?;
            accounts.insert(harness.clone(), allowed);
        }
        let at_limit = agents_usage_store::reached(connection, machine, tx.now().as_millisecond())?;
        Ok(Self { choices, installed, offered, accounts, kept, at_limit })
    }

    pub(crate) fn check(&self, choice: &Choice, now: bool) -> Result<()> {
        match self.problem(choice, now) {
            Some((code, text)) => {
                Err(Error::conflict(code, format!("{text} You can choose:\n{}", self.listed())))
            }
            None => Ok(()),
        }
    }

    fn problem(&self, choice: &Choice, now: bool) -> Option<(&'static str, String)> {
        let harness = &choice.harness;
        if let Some(refused) = self.choices.refuse(choice) {
            return Some(refused);
        }
        if self.installed.as_ref().is_some_and(|all| !all.contains(harness)) {
            return Some(("harness_missing", format!("{harness} is not installed on this machine.")));
        }
        let accounts = self.accounts.get(harness);
        let account = choice.account.or(accounts.and_then(|accounts| accounts.usual));
        let seat = Seat { harness: harness.clone(), account: account.unwrap_or_default() };
        let is_allowed =
            accounts.is_none_or(|all| all.accounts.iter().any(|one| one.account == seat.account));
        if !is_allowed && self.kept.as_ref() != Some(&seat) {
            return Some((
                "account_not_allowed",
                format!("The user doesn't allow this account of {harness} here."),
            ));
        }
        if let Some(until) = self.at_limit.get(&seat).filter(|_| now) {
            return Some((
                "usage_limit",
                format!("The usage limit of {harness} is reached{}.", ending(*until)),
            ));
        }
        // What isn't known here, the machine checks: the turn fails rather than run with something else.
        let offered = self.offered.get(harness)?;
        if let Some(model) = &choice.model
            && check_setting(offered, MODEL, &Value::from(model.as_str())).is_err()
        {
            return Some(("no_such_model", format!("{harness} has no model {model}.")));
        }
        None
    }

    fn listed(&self) -> String {
        let all: Vec<&String> = match (&self.installed, &self.choices.allowed) {
            (Some(installed), _) => installed.iter().filter(|name| self.choices.allows(name)).collect(),
            (None, Some(allowed)) => allowed.iter().map(|one| &one.harness).collect(),
            (None, None) => return "The machine hasn't said yet what is installed.".into(),
        };
        if all.is_empty() {
            return "Nothing that the user allows is installed. Ask them.".into();
        }
        all.into_iter().map(|harness| self.line(harness)).collect::<Vec<_>>().join("\n")
    }

    /// `codex: models small, large; effort low, high; usage limit reached until …`
    fn line(&self, harness: &str) -> String {
        let offered = self.offered.get(harness);
        let mut models = listed(offered, MODEL);
        if let Some(allowed) = self.choices.models(harness) {
            if models.is_empty() {
                models = allowed.to_vec();
            }
            models.retain(|model| allowed.contains(model));
        }
        let effort = listed(offered, EFFORT);
        let mut parts = Vec::new();
        if models.is_empty() {
            parts.push("models are not known yet".to_owned());
        } else {
            parts.push(format!("models {}", models.join(", ")));
        }
        if !effort.is_empty() {
            parts.push(format!("effort {}", effort.join(", ")));
        }
        parts.extend(self.accounts_of(harness));
        format!("{harness}: {}", parts.join("; "))
    }
}

impl Place {
    /// Names only matter if there is more than one.
    fn accounts_of(&self, harness: &str) -> Option<String> {
        let all = &self.accounts.get(harness)?.accounts;
        let limit = |one: &NamedAccount| {
            let seat = Seat { harness: harness.into(), account: one.account };
            self.at_limit.get(&seat).map(|until| format!("usage limit reached{}", ending(*until)))
        };
        if let [only] = all.as_slice() {
            return limit(only);
        }
        let named = all.iter().map(|one| match limit(one) {
            Some(limit) => format!("{} ({limit})", one.name),
            None => one.name.clone(),
        });
        Some(format!("accounts {}", named.collect::<Vec<_>>().join(", ")))
    }
}

fn ending(until: Option<i64>) -> String {
    let until = until.and_then(|at| Timestamp::from_millisecond(at).ok());
    until.map_or_else(String::new, |at| format!(" until {at:.0}"))
}
