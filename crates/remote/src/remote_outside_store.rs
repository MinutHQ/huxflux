use huxflux_kernel::{Error, Result};
use rusqlite::{Connection, OptionalExtension, Row, params};
use url::Url;

use crate::remote_outside_model::{Certificate, Issued, Setting};

pub(crate) fn setting(connection: &Connection) -> Result<Option<Setting>> {
    let sql = "SELECT is_on, issuer, unseal(account, 'outside-account'), failures, problem, again_at_ms
         FROM remote_outside";
    let read = |row: &Row<'_>| {
        let (issuer, account): (String, _) = (row.get(1)?, row.get(2)?);
        Ok((issuer, (row.get(0)?, account, row.get(3)?, row.get(4)?, row.get(5)?)))
    };
    let Some((issuer, rest)) = connection.query_row(sql, [], read).optional()? else { return Ok(None) };
    let (is_on, account, failures, problem, again_at_ms) = rest;
    let issuer = Url::parse(&issuer).map_err(Error::internal)?;
    Ok(Some(Setting { is_on, issuer, account, failures, problem, again_at_ms }))
}

pub(crate) fn is_on(connection: &Connection) -> Result<bool> {
    Ok(setting(connection)?.is_some_and(|setting| setting.is_on))
}

pub(crate) fn save_setting(connection: &Connection, setting: &Setting) -> Result<()> {
    let sql = "INSERT OR REPLACE INTO remote_outside
             (only_one, is_on, issuer, account, failures, problem, again_at_ms)
         VALUES (1, ?1, ?2, seal(?3, 'outside-account'), ?4, ?5, ?6)";
    let Setting { is_on, issuer, account, failures, problem, again_at_ms } = setting;
    connection.execute(sql, params![is_on, issuer.as_str(), account, failures, problem, again_at_ms])?;
    Ok(())
}

/// Changes nothing if the user has chosen another issuer since.
pub(crate) fn save_account(connection: &Connection, issuer: &Url, account: &str) -> Result<()> {
    let sql = "UPDATE remote_outside SET account = seal(?1, 'outside-account') WHERE issuer = ?2";
    connection.execute(sql, params![account, issuer.as_str()])?;
    Ok(())
}

pub(crate) fn save_try(
    connection: &Connection,
    failures: u32,
    problem: Option<&str>,
    again_at_ms: i64,
) -> Result<()> {
    let sql = "UPDATE remote_outside SET failures = ?1, problem = ?2, again_at_ms = ?3";
    connection.execute(sql, params![failures, problem, again_at_ms])?;
    Ok(())
}

/// The newest one for this name that still has its key.
pub(crate) fn issued(connection: &Connection, name: &str) -> Result<Option<Issued>> {
    let sql = "SELECT serial, from_ms, ends_at_ms, chain, unseal(key, serial) FROM remote_certificates
         WHERE name = ?1 AND key IS NOT NULL ORDER BY from_ms DESC LIMIT 1";
    let read = |row: &Row<'_>| Ok(Issued { about: certificate(row)?, chain: row.get(3)?, key: row.get(4)? });
    Ok(connection.query_row(sql, [name], read).optional()?)
}

/// In place of the earlier one, whose key is deleted.
pub(crate) fn save_issued(connection: &Connection, name: &str, issued: &Issued) -> Result<()> {
    connection.execute("UPDATE remote_certificates SET chain = NULL, key = NULL", [])?;
    let sql = "INSERT OR REPLACE INTO remote_certificates (serial, name, from_ms, ends_at_ms, chain, key)
         VALUES (?1, ?2, ?3, ?4, ?5, seal(?6, ?1))";
    let Issued { about: Certificate { serial, from_ms, ends_at_ms }, chain, key } = issued;
    connection.execute(sql, params![serial, name, from_ms, ends_at_ms, chain, key])?;
    Ok(())
}

pub(crate) fn certificates(connection: &Connection) -> Result<Vec<Certificate>> {
    let sql = "SELECT serial, from_ms, ends_at_ms FROM remote_certificates ORDER BY from_ms DESC, serial";
    let mut select = connection.prepare_cached(sql)?;
    let rows = select.query_map([], certificate)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn certificate(row: &Row<'_>) -> rusqlite::Result<Certificate> {
    Ok(Certificate { serial: row.get(0)?, from_ms: row.get(1)?, ends_at_ms: row.get(2)? })
}

/// The name is gone with the relay, and never comes back.
pub(crate) fn forget_outside(connection: &Connection) -> Result<()> {
    connection.execute("DELETE FROM remote_outside", [])?;
    connection.execute("DELETE FROM remote_certificates", [])?;
    Ok(())
}
