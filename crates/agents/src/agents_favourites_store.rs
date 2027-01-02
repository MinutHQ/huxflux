use huxflux_kernel::Result;
use rusqlite::Connection;

use crate::{agents_favourites::FavouriteModels, agents_rows::parsed, agents_store::one};

pub(crate) fn favourites(connection: &Connection) -> Result<FavouriteModels> {
    let sql = "SELECT models FROM agents_favourites";
    Ok(one(connection, sql, [], |row| parsed(row, "models"))?.flatten().unwrap_or_default())
}

pub(crate) fn save_favourites(connection: &Connection, favourites: &FavouriteModels) -> Result<()> {
    let sql = "INSERT OR REPLACE INTO agents_favourites (id, models) VALUES (1, ?1)";
    connection.execute(sql, [serde_json::to_string(favourites)?])?;
    Ok(())
}
