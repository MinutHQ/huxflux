use huxflux_kernel::{ArtifactId, Error, Result, ServerId};
use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};

use crate::{
    exchange_credentials::Credentials,
    exchange_model::{Link, Server},
};

pub(crate) fn broken(error: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error))
}

fn server_row(row: &Row<'_>) -> rusqlite::Result<Server> {
    let text = |column: &str| row.get::<_, String>(column);
    Ok(Server {
        id: text("id")?.parse().map_err(broken)?,
        url: row.get("url")?,
        name: row.get("name")?,
        person: row.get("person")?,
        person_name: row.get("person_name")?,
        features: serde_json::from_str(&text("features")?).map_err(broken)?,
        limits: serde_json::from_str(&text("limits")?).map_err(broken)?,
        signed_in: row.get("signed_in")?,
        api: row.get("api")?,
        created_at_ms: row.get("created_at_ms")?,
    })
}

const SERVERS: &str = "SELECT id, url, api, name, person, person_name, features, limits, created_at_ms,
                           token IS NOT NULL AS signed_in FROM exchange_servers";

/// The oldest first.
pub(crate) fn servers(connection: &Connection) -> Result<Vec<Server>> {
    let mut query = connection.prepare_cached(&format!("{SERVERS} ORDER BY created_at_ms, id"))?;
    Ok(query.query_map([], server_row)?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn server(connection: &Connection, id: ServerId) -> Result<Option<Server>> {
    Ok(connection.query_row(&format!("{SERVERS} WHERE id = ?1"), [id.to_string()], server_row).optional()?)
}

/// Only for requests to exactly this server. `None` if the user has to sign in again.
pub(crate) fn credentials(connection: &Connection, id: ServerId) -> Result<Option<Credentials>> {
    let sql = "SELECT unseal(token, 'artifact-server') FROM exchange_servers WHERE id = ?1";
    let sealed: Option<Option<String>> =
        connection.query_row(sql, [id.to_string()], |row| row.get(0)).optional()?;
    Ok(sealed.flatten().map(|sealed| serde_json::from_str(&sealed)).transpose()?)
}

pub(crate) fn save_credentials(connection: &Connection, id: ServerId, new: &Credentials) -> Result<()> {
    let sql = "UPDATE exchange_servers SET token = seal(?2, 'artifact-server') WHERE id = ?1";
    connection.execute(sql, [id.to_string(), serde_json::to_string(new)?])?;
    Ok(())
}

/// In place of what was known of the same person there. Returns its ID.
pub(crate) fn save_server(
    connection: &Connection,
    new: &Server,
    credentials: &Credentials,
) -> Result<ServerId> {
    let token = serde_json::to_string(credentials)?;
    let sql = "INSERT INTO exchange_servers
                   (id, url, api, name, person, person_name, features, limits, token, created_at_ms)
               VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, seal(?9, 'artifact-server'), ?10)
               ON CONFLICT (url, person) DO UPDATE SET api = excluded.api, name = excluded.name,
                   person_name = excluded.person_name, features = excluded.features,
                   limits = excluded.limits, token = excluded.token
               RETURNING id";
    let (features, limits) = (serde_json::to_string(&new.features)?, serde_json::to_string(&new.limits)?);
    let Server { id, url, api, name, person, person_name, created_at_ms, .. } = new;
    let values =
        params![id.to_string(), url, api, name, person, person_name, features, limits, token, created_at_ms];
    let id: String = connection.query_row(sql, values, |row| row.get(0))?;
    id.parse().map_err(Error::internal)
}

pub(crate) fn sign_out(connection: &Connection, id: ServerId) -> Result<()> {
    connection.execute("UPDATE exchange_servers SET token = NULL WHERE id = ?1", [id.to_string()])?;
    Ok(())
}

/// With its links and pushes.
pub(crate) fn remove_server(connection: &Connection, id: ServerId) -> Result<()> {
    connection.execute("DELETE FROM exchange_servers WHERE id = ?1", [id.to_string()])?;
    Ok(())
}

fn link_row(row: &Row<'_>) -> rusqlite::Result<Link> {
    Ok(Link {
        artifact: row.get::<_, String>("artifact")?.parse().map_err(broken)?,
        server: row.get::<_, String>("server")?.parse().map_err(broken)?,
        remote: row.get("remote")?,
        synced: row.get("synced")?,
    })
}

pub(crate) fn link(connection: &Connection, artifact: ArtifactId) -> Result<Option<Link>> {
    let sql = "SELECT * FROM exchange_links WHERE artifact = ?1";
    Ok(connection.query_row(sql, [artifact.to_string()], link_row).optional()?)
}

pub(crate) fn link_to(connection: &Connection, server: ServerId, remote: &str) -> Result<Option<Link>> {
    let sql = "SELECT * FROM exchange_links WHERE server = ?1 AND remote = ?2";
    Ok(connection.query_row(sql, [&server.to_string(), remote], link_row).optional()?)
}

pub(crate) fn links(connection: &Connection, server: ServerId) -> Result<Vec<Link>> {
    let mut query = connection.prepare_cached("SELECT * FROM exchange_links WHERE server = ?1")?;
    Ok(query.query_map([server.to_string()], link_row)?.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn save_link(connection: &Connection, link: &Link) -> Result<()> {
    let sql = "INSERT INTO exchange_links (artifact, server, remote, synced) VALUES (?1, ?2, ?3, ?4)
               ON CONFLICT (artifact) DO UPDATE SET synced = excluded.synced";
    let Link { artifact, server, remote, synced } = link;
    connection.execute(sql, params![artifact.to_string(), server.to_string(), remote, synced])?;
    Ok(())
}

pub(crate) fn remove_link(connection: &Connection, artifact: ArtifactId) -> Result<()> {
    connection.execute("DELETE FROM exchange_links WHERE artifact = ?1", [artifact.to_string()])?;
    Ok(())
}
