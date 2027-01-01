use huxflux_kernel::{Account, MachineId, Result};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{
    machines_accounts::{AccountPlace, DefaultAccount, NamedAccount},
    machines_store::broken,
};

fn account(row: &Row<'_>) -> rusqlite::Result<Account> {
    row.get::<_, String>("account")?.parse().map_err(broken)
}

/// Only those with a name of their own, oldest first.
pub(crate) fn accounts(connection: &Connection, machine: MachineId) -> Result<Vec<NamedAccount>> {
    let sql = "SELECT * FROM machines_accounts WHERE machine = ?1 ORDER BY harness, account";
    let row = |row: &Row<'_>| {
        Ok(NamedAccount { harness: row.get("harness")?, account: account(row)?, name: row.get("name")? })
    };
    let mut statement = connection.prepare_cached(sql)?;
    Ok(statement.query_map([machine.to_string()], row)?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn save(connection: &Connection, machine: MachineId, named: &NamedAccount) -> Result<()> {
    connection.execute(
        "INSERT INTO machines_accounts (machine, harness, account, name) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT (machine, harness, account) DO UPDATE SET name = excluded.name",
        params![machine.to_string(), named.harness, named.account.to_string(), named.name],
    )?;
    Ok(())
}

/// Also where new agents got it. False if it isn't there.
pub(crate) fn remove(connection: &Connection, machine: MachineId, id: Account) -> Result<bool> {
    let which = params![machine.to_string(), id.to_string()];
    connection.execute("DELETE FROM machines_default_accounts WHERE machine = ?1 AND account = ?2", which)?;
    Ok(connection.execute("DELETE FROM machines_accounts WHERE machine = ?1 AND account = ?2", which)? > 0)
}

pub(crate) fn default(
    connection: &Connection,
    (machine, harness): (MachineId, &str),
    place: &str,
) -> Result<Option<Account>> {
    let sql = "SELECT account FROM machines_default_accounts
               WHERE machine = ?1 AND harness = ?2 AND place = ?3";
    let mut statement = connection.prepare_cached(sql)?;
    Ok(statement.query_row(params![machine.to_string(), harness, place], account).optional()?)
}

pub(crate) fn defaults(connection: &Connection) -> Result<Vec<DefaultAccount>> {
    let row = |row: &Row<'_>| {
        let place: String = row.get("place")?;
        // The start of an ID says what it is.
        let place = AccountPlace { repository: place.parse().ok(), project: place.parse().ok() };
        Ok(DefaultAccount {
            machine: row.get::<_, String>("machine")?.parse().map_err(broken)?,
            harness: row.get("harness")?,
            place,
            account: account(row)?,
        })
    };
    let sql = "SELECT * FROM machines_default_accounts ORDER BY machine, harness, place";
    let mut statement = connection.prepare_cached(sql)?;
    Ok(statement.query_map([], row)?.collect::<rusqlite::Result<_>>()?)
}

/// Without an account, what is less important decides again.
pub(crate) fn save_default(
    connection: &Connection,
    (machine, harness): (MachineId, &str),
    place: &str,
    account: Option<Account>,
) -> Result<()> {
    let machine = machine.to_string();
    match account {
        Some(account) => connection.execute(
            "INSERT OR REPLACE INTO machines_default_accounts (machine, harness, place, account)
             VALUES (?1, ?2, ?3, ?4)",
            params![machine, harness, place, account.to_string()],
        )?,
        None => connection.execute(
            "DELETE FROM machines_default_accounts WHERE machine = ?1 AND harness = ?2 AND place = ?3",
            params![machine, harness, place],
        )?,
    };
    Ok(())
}
