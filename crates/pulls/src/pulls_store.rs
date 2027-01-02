use std::{collections::BTreeMap, str::FromStr};

use huxflux_kernel::{AgentId, Limit, PullId, Result, WorkspaceId};
use rusqlite::{Connection, OptionalExtension, Params, Row, params, types::Type};
use serde::de::DeserializeOwned;

use crate::pulls_model::{Link, PullRecord, Trouble, Wanted};

/// What is known about a repository on a code host.
#[derive(Clone, Debug, Default)]
pub(crate) struct Place {
    pub(crate) name: String,
    pub(crate) current: Option<String>,
    pub(crate) parent: Option<String>,
    pub(crate) cursor: Option<String>,
    pub(crate) revision: i64,
    pub(crate) read_at_ms: i64,
    pub(crate) next_at_ms: Option<i64>,
    pub(crate) wait_until_ms: i64,
    pub(crate) failures: u32,
    pub(crate) problem: Option<Trouble>,
    /// The user wants to know now whether it can be read.
    pub(crate) is_asked: bool,
}

/// The sign-in of one code host.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Account {
    pub(crate) wait_until_ms: i64,
    pub(crate) failures: u32,
    pub(crate) problem: Option<Trouble>,
}

fn broken(error: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
}

fn id<T: FromStr<Err: std::error::Error + Send + Sync + 'static>>(text: &str) -> rusqlite::Result<T> {
    text.parse().map_err(broken)
}

fn json<T: DeserializeOwned>(row: &Row<'_>, column: &str) -> rusqlite::Result<Option<T>> {
    let text: Option<String> = row.get(column)?;
    text.map(|text| serde_json::from_str(&text)).transpose().map_err(broken)
}

fn text<T: serde::Serialize>(value: Option<&T>) -> Result<Option<String>> {
    Ok(value.map(serde_json::to_string).transpose()?)
}

fn many<T>(
    connection: &Connection,
    sql: &str,
    values: impl Params,
    row: fn(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    Ok(connection.prepare_cached(sql)?.query_map(values, row)?.collect::<rusqlite::Result<_>>()?)
}

fn one<T>(
    connection: &Connection,
    sql: &str,
    values: impl Params,
    row: fn(&Row<'_>) -> rusqlite::Result<T>,
) -> Result<Option<T>> {
    Ok(connection.prepare_cached(sql)?.query_row(values, row).optional()?)
}

fn pull_row(row: &Row<'_>) -> rusqlite::Result<PullRecord> {
    Ok(PullRecord {
        id: id(&row.get::<_, String>("id")?)?,
        host: row.get("host")?,
        repository: row.get("repository")?,
        number: row.get("number")?,
        summary: json(row, "summary")?,
        details: json(row, "details")?,
        read_at_ms: row.get("read_at_ms")?,
        commit_at_ms: row.get("commit_at_ms")?,
        wanted: match row.get("wanted")? {
            0 => Wanted::No,
            1 => Wanted::InBackground,
            _ => Wanted::ByUser,
        },
        problem: json(row, "problem")?,
    })
}

pub(crate) fn pull(connection: &Connection, id: PullId) -> Result<Option<PullRecord>> {
    one(connection, "SELECT * FROM pulls WHERE id = ?1", [id.to_string()], pull_row)
}

pub(crate) fn pulls(connection: &Connection) -> Result<Vec<PullRecord>> {
    many(connection, "SELECT * FROM pulls ORDER BY id DESC", [], pull_row)
}

/// Without the details of closed ones, which are long and would be read again and again for nothing.
pub(crate) fn pulls_in(connection: &Connection, host: &str, repository: &str) -> Result<Vec<PullRecord>> {
    let sql = "SELECT id, host, repository, number, summary, read_at_ms, commit_at_ms, wanted, problem,
                   CASE WHEN summary ->> 'state' IN ('merged', 'closed') THEN NULL ELSE details END AS details
               FROM pulls WHERE host = ?1 AND repository = ?2 ORDER BY number";
    many(connection, sql, [host, repository], pull_row)
}

/// Missing details stay as they were saved.
pub(crate) fn save_pull(connection: &Connection, pull: &PullRecord) -> Result<()> {
    connection
        .prepare_cached(
            "INSERT INTO pulls (id, host, repository, number, summary, details, read_at_ms, commit_at_ms,
                 wanted, problem) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
             ON CONFLICT (id) DO UPDATE SET repository = ?3, summary = ?5,
                 details = coalesce(?6, details), read_at_ms = ?7,
                 commit_at_ms = ?8, wanted = ?9, problem = ?10",
        )?
        .execute(params![
            pull.id.to_string(),
            pull.host,
            pull.repository,
            pull.number,
            text(pull.summary.as_ref())?,
            text(pull.details.as_ref())?,
            pull.read_at_ms,
            pull.commit_at_ms,
            pull.wanted as u8,
            text(pull.problem.as_ref())?,
        ])?;
    Ok(())
}

pub(crate) fn delete_pull(connection: &Connection, id: PullId) -> Result<()> {
    connection.execute("DELETE FROM pulls WHERE id = ?1", [id.to_string()])?;
    Ok(())
}

/// Those whose details are to be read, with what the user waits for first.
pub(crate) fn wanted(connection: &Connection, host: &str) -> Result<Vec<(String, u64, bool)>> {
    let sql = "SELECT repository, number, wanted FROM pulls WHERE host = ?1 AND wanted > 0
               ORDER BY wanted DESC, repository, number";
    let row = |row: &Row<'_>| Ok((row.get(0)?, row.get(1)?, row.get::<_, u8>(2)? > 1));
    many(connection, sql, [host], row)
}

pub(crate) fn links(connection: &Connection, pull: PullId) -> Result<Vec<(Link, i64)>> {
    let sql = "SELECT agent, state, since_ms FROM pulls_links WHERE pull = ?1 AND state <> 'removed'
               ORDER BY rowid";
    let row = |row: &Row<'_>| {
        let is_by_user = row.get::<_, String>(1)? == "added";
        Ok((Link { agent: id(&row.get::<_, String>(0)?)?, is_by_user }, row.get(2)?))
    };
    many(connection, sql, [pull.to_string()], row)
}

/// False if they were linked before, or if the user removed the link.
pub(crate) fn add_found_link(
    connection: &Connection,
    pull: PullId,
    agent: AgentId,
    since_ms: i64,
) -> Result<bool> {
    let sql = "INSERT INTO pulls_links (pull, agent, state, since_ms) VALUES (?1, ?2, 'found', ?3)
               ON CONFLICT DO NOTHING";
    let values = params![pull.to_string(), agent.to_string(), since_ms];
    Ok(connection.prepare_cached(sql)?.execute(values)? > 0)
}

/// What the user decided stays.
pub(crate) fn choose_link(
    connection: &Connection,
    pull: PullId,
    agent: AgentId,
    is_linked: bool,
    since_ms: i64,
) -> Result<()> {
    connection.execute(
        "INSERT INTO pulls_links (pull, agent, state, since_ms) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT DO UPDATE SET state = ?3",
        params![pull.to_string(), agent.to_string(), if is_linked { "added" } else { "removed" }, since_ms],
    )?;
    Ok(())
}

/// After a repository was renamed, when both names have the same pull request.
pub(crate) fn move_links(connection: &Connection, from: PullId, to: PullId) -> Result<()> {
    let (from, to) = (from.to_string(), to.to_string());
    let links = "INSERT OR IGNORE INTO pulls_links (pull, agent, state, since_ms)
                 SELECT ?2, agent, state, since_ms FROM pulls_links WHERE pull = ?1";
    connection.execute(links, [&from, &to])?;
    let told = "INSERT OR IGNORE INTO pulls_told (pull, agent, news)
                SELECT ?2, agent, news FROM pulls_told WHERE pull = ?1";
    connection.execute(told, [&from, &to])?;
    Ok(())
}

pub(crate) fn pulls_of(connection: &Connection, agent: AgentId) -> Result<Vec<PullRecord>> {
    let sql = "SELECT p.* FROM pulls p JOIN pulls_links l ON l.pull = p.id
               WHERE l.agent = ?1 AND l.state <> 'removed' ORDER BY p.id DESC";
    many(connection, sql, [agent.to_string()], pull_row)
}

/// False if the agent was told before.
pub(crate) fn add_told(connection: &Connection, pull: PullId, agent: AgentId, news: &str) -> Result<bool> {
    let sql = "INSERT INTO pulls_told (pull, agent, news) VALUES (?1, ?2, ?3) ON CONFLICT DO NOTHING";
    let values = [&pull.to_string(), &agent.to_string(), news];
    Ok(connection.prepare_cached(sql)?.execute(values)? > 0)
}

pub(crate) fn was_told(connection: &Connection, pull: PullId, agent: AgentId, news: &str) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM pulls_told WHERE pull = ?1 AND agent = ?2 AND news = ?3)";
    let values = [&pull.to_string(), &agent.to_string(), news];
    Ok(connection.prepare_cached(sql)?.query_row(values, |row| row.get(0))?)
}

fn place_row(row: &Row<'_>) -> rusqlite::Result<Place> {
    Ok(Place {
        name: row.get("name")?,
        current: row.get("current")?,
        parent: row.get("parent")?,
        cursor: row.get("cursor")?,
        revision: row.get("revision")?,
        read_at_ms: row.get("read_at_ms")?,
        next_at_ms: row.get("next_at_ms")?,
        wait_until_ms: row.get("wait_until_ms")?,
        failures: row.get("failures")?,
        problem: json(row, "problem")?,
        is_asked: row.get("is_asked")?,
    })
}

pub(crate) fn place(connection: &Connection, host: &str, name: &str) -> Result<Option<Place>> {
    let sql = "SELECT * FROM pulls_repositories WHERE host = ?1 AND name = ?2";
    one(connection, sql, [host, name], place_row)
}

/// Those that are to be read some time, the most urgent first.
pub(crate) fn places_to_read(connection: &Connection, host: &str) -> Result<Vec<Place>> {
    let sql = "SELECT * FROM pulls_repositories WHERE host = ?1 AND next_at_ms IS NOT NULL
               ORDER BY max(next_at_ms, wait_until_ms)";
    many(connection, sql, [host], place_row)
}

/// Those that are read come first.
pub(crate) fn places(connection: &Connection, host: &str) -> Result<Vec<Place>> {
    let sql =
        "SELECT * FROM pulls_repositories WHERE host = ?1 ORDER BY next_at_ms IS NULL, next_at_ms, name";
    many(connection, sql, [host], place_row)
}

pub(crate) fn places_in_trouble(connection: &Connection, host: &str) -> Result<BTreeMap<String, Trouble>> {
    let sql = "SELECT * FROM pulls_repositories WHERE host = ?1 AND problem IS NOT NULL";
    let places = many(connection, sql, [host], place_row)?;
    Ok(places.into_iter().filter_map(|place| Some((place.name, place.problem?))).collect())
}

pub(crate) fn save_place(connection: &Connection, host: &str, place: &Place) -> Result<()> {
    connection
        .prepare_cached(
            "INSERT OR REPLACE INTO pulls_repositories (host, name, current, parent, cursor, revision,
                 read_at_ms, next_at_ms, wait_until_ms, failures, problem, is_asked)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
        )?
        .execute(params![
            host,
            place.name,
            place.current,
            place.parent,
            place.cursor,
            place.revision,
            place.read_at_ms,
            place.next_at_ms,
            place.wait_until_ms,
            place.failures,
            text(place.problem.as_ref())?,
            place.is_asked,
        ])?;
    Ok(())
}

/// Whether the user still waits for an answer of this host.
pub(crate) fn is_checking(connection: &Connection, host: &str) -> Result<bool> {
    let sql = "SELECT 1 FROM pulls_repositories WHERE host = ?1 AND is_asked = 1";
    Ok(connection.prepare_cached(sql)?.exists([host])?)
}

/// The answer was about the whole host.
pub(crate) fn stop_checking(connection: &Connection, host: &str) -> Result<()> {
    let sql = "UPDATE pulls_repositories SET is_asked = 0 WHERE host = ?1 AND is_asked = 1";
    connection.prepare_cached(sql)?.execute([host])?;
    Ok(())
}

/// False if it was known.
pub(crate) fn add_source(
    connection: &Connection,
    host: &str,
    repository: &str,
    workspace: WorkspaceId,
    address: &str,
) -> Result<bool> {
    let sql = "INSERT INTO pulls_sources (host, repository, workspace, address) VALUES (?1, ?2, ?3, ?4)
               ON CONFLICT DO NOTHING";
    let values = [host, repository, &workspace.to_string(), address];
    Ok(connection.prepare_cached(sql)?.execute(values)? > 0)
}

/// The work that can have a pull request in a repository: it was published there, or to a fork of it.
/// Also returns the address and the name of the repository that it was published to.
pub(crate) fn sources(
    connection: &Connection,
    host: &str,
    repository: &str,
) -> Result<Vec<(WorkspaceId, String, String)>> {
    let sql = "SELECT s.workspace, s.address, coalesce(r.current, r.name) FROM pulls_sources s
               JOIN pulls_repositories r ON r.host = s.host AND r.name = s.repository
               WHERE s.host = ?1 AND (coalesce(r.current, r.name) = ?2 OR r.parent = ?2)
               ORDER BY s.workspace";
    let row = |row: &Row<'_>| Ok((id(&row.get::<_, String>(0)?)?, row.get(1)?, row.get(2)?));
    many(connection, sql, [host, repository], row)
}

pub(crate) fn account(connection: &Connection, host: &str) -> Result<Account> {
    let row = |row: &Row<'_>| {
        Ok(Account {
            wait_until_ms: row.get("wait_until_ms")?,
            failures: row.get("failures")?,
            problem: json(row, "problem")?,
        })
    };
    Ok(one(connection, "SELECT * FROM pulls_accounts WHERE host = ?1", [host], row)?.unwrap_or_default())
}

/// The hosts that don't accept the user's sign-in, with why.
pub(crate) fn signed_out(connection: &Connection) -> Result<Vec<(String, Trouble)>> {
    let sql = "SELECT host, problem FROM pulls_accounts
               WHERE problem ->> 'code' = 'not_signed_in' ORDER BY host";
    let row = |row: &Row<'_>| Ok(json(row, "problem")?.map(|problem| (row.get("host"), problem)));
    let found = many(connection, sql, [], row)?.into_iter().flatten();
    found.map(|(host, problem)| Ok((host?, problem))).collect()
}

pub(crate) fn save_account(connection: &Connection, host: &str, account: &Account) -> Result<()> {
    let sql = "INSERT OR REPLACE INTO pulls_accounts (host, wait_until_ms, failures, problem)
               VALUES (?1, ?2, ?3, ?4)";
    let problem = text(account.problem.as_ref())?;
    connection.prepare_cached(sql)?.execute(params![
        host,
        account.wait_until_ms,
        account.failures,
        problem
    ])?;
    Ok(())
}

pub(crate) fn limit(connection: &Connection, host: &str, name: &str) -> Result<Option<Limit>> {
    let row = |row: &Row<'_>| {
        Ok(Limit {
            size: row.get("size")?,
            remaining: row.get("remaining")?,
            resets_at_ms: row.get("resets_at_ms")?,
            own: row.get("own")?,
            last_at_ms: row.get("last_at_ms")?,
        })
    };
    one(connection, "SELECT * FROM pulls_limits WHERE host = ?1 AND name = ?2", [host, name], row)
}

pub(crate) fn save_limit(connection: &Connection, host: &str, name: &str, limit: &Limit) -> Result<()> {
    let sql = "INSERT OR REPLACE INTO pulls_limits (host, name, size, remaining, resets_at_ms, own,
                   last_at_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)";
    let Limit { size, remaining, resets_at_ms, own, last_at_ms } = *limit;
    let values = params![host, name, size, remaining, resets_at_ms, own, last_at_ms];
    connection.prepare_cached(sql)?.execute(values)?;
    Ok(())
}
