use huxflux_kernel::{ProfileId, Result};
use huxflux_policy::Scope;
use huxflux_protocol::Isolation;
use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};
use serde_json::Value;

use crate::profiles_model::{Access, ProfileContent};

pub(crate) fn broken(error: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
}

fn read_profile(row: &Row<'_>) -> rusqlite::Result<(ProfileId, ProfileContent)> {
    let content = serde_json::from_str(&row.get::<_, String>("content")?).map_err(broken)?;
    Ok((row.get::<_, String>("id")?.parse().map_err(broken)?, content))
}

pub(crate) fn profiles(connection: &Connection) -> Result<Vec<(ProfileId, ProfileContent)>> {
    let mut statement = connection.prepare_cached("SELECT id, content FROM profiles ORDER BY name")?;
    let rows = statement.query_map([], read_profile)?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn profile(connection: &Connection, id: ProfileId) -> Result<Option<ProfileContent>> {
    let found = connection
        .prepare_cached("SELECT id, content FROM profiles WHERE id = ?1")?
        .query_row([id.to_string()], read_profile)
        .optional()?;
    Ok(found.map(|(_, content)| content))
}

pub(crate) fn id_of(connection: &Connection, name: &str) -> Result<Option<ProfileId>> {
    let found = connection
        .prepare_cached("SELECT id, content FROM profiles WHERE name = ?1")?
        .query_row([name], read_profile)
        .optional()?;
    Ok(found.map(|(id, _)| id))
}

pub(crate) fn save_profile(connection: &Connection, id: ProfileId, content: &ProfileContent) -> Result<()> {
    connection.execute(
        "INSERT INTO profiles (id, name, content) VALUES (?1, ?2, ?3)
         ON CONFLICT (id) DO UPDATE SET name = excluded.name, content = excluded.content",
        params![id.to_string(), content.name, serde_json::to_string(content)?],
    )?;
    Ok(())
}

pub(crate) fn remove_profile(connection: &Connection, id: ProfileId) -> Result<()> {
    connection.execute("DELETE FROM profiles WHERE id = ?1", [id.to_string()])?;
    Ok(())
}

pub(crate) fn is_used(connection: &Connection, id: ProfileId) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM profiles_access WHERE profile = ?1)";
    Ok(connection.prepare_cached(sql)?.query_row([id.to_string()], |row| row.get(0))?)
}

pub(crate) fn access(connection: &Connection, scope: Scope) -> Result<Option<Access>> {
    let access = connection
        .prepare_cached("SELECT isolation, profile, browser FROM profiles_access WHERE scope = ?1")?
        .query_row([scope.to_string()], |row| {
            let profile: Option<String> = row.get("profile")?;
            Ok(Access {
                isolation: serde_json::from_value(Value::String(row.get("isolation")?)).map_err(broken)?,
                profile: profile.map(|id| id.parse()).transpose().map_err(broken)?,
                browser: row.get("browser")?,
            })
        })
        .optional()?;
    Ok(access)
}

pub(crate) fn save_access(connection: &Connection, scope: Scope, access: Option<Access>) -> Result<()> {
    let scope = scope.to_string();
    let Some(Access { isolation, profile, browser }) = access else {
        connection.execute("DELETE FROM profiles_access WHERE scope = ?1", [scope])?;
        return Ok(());
    };
    connection.execute(
        "INSERT INTO profiles_access (scope, isolation, profile, browser) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT DO UPDATE SET isolation = excluded.isolation, profile = excluded.profile,
             browser = excluded.browser",
        params![scope, named(isolation)?, profile.map(|id| id.to_string()), browser],
    )?;
    Ok(())
}

fn named(isolation: Isolation) -> Result<String> {
    let name = serde_json::to_value(isolation)?;
    Ok(name.as_str().unwrap_or_default().to_owned())
}
