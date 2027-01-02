use huxflux_kernel::Result;
use rusqlite::Connection;

use crate::{agents_defaults::NewChats, agents_rows::parsed, agents_store::one};

pub(crate) fn defaults(connection: &Connection) -> Result<NewChats> {
    let sql = "SELECT defaults FROM agents_new_chats";
    Ok(one(connection, sql, [], |row| parsed(row, "defaults"))?.flatten().unwrap_or_default())
}

pub(crate) fn save_defaults(connection: &Connection, defaults: &NewChats) -> Result<()> {
    let sql = "INSERT OR REPLACE INTO agents_new_chats (id, defaults) VALUES (1, ?1)";
    connection.execute(sql, [serde_json::to_string(defaults)?])?;
    Ok(())
}
