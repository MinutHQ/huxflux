use huxflux_kernel::{FileHash, Result};
use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};

use crate::{
    files_model::{StoredFile, Who},
    files_pictures::Pixels,
};

fn file_row(row: &Row<'_>) -> rusqlite::Result<StoredFile> {
    let hash: String = row.get("hash")?;
    let broken = |error| rusqlite::Error::FromSqlConversionFailure(0, Type::Text, Box::new(error));
    Ok(StoredFile {
        hash: hash.parse().map_err(broken)?,
        size: row.get("size")?,
        media_type: row.get("media_type")?,
        pixels: row
            .get::<_, Option<u32>>("width")?
            .zip(row.get("height")?)
            .map(|(width, height)| Pixels { width, height }),
    })
}

pub(crate) fn exists(connection: &Connection, hash: FileHash) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM files WHERE hash = ?1)";
    Ok(connection.prepare_cached(sql)?.query_row([hash.to_string()], |row| row.get(0))?)
}

/// `None` too if this one has no access.
pub(crate) fn file_for(connection: &Connection, who: Who, hash: FileHash) -> Result<Option<StoredFile>> {
    let sql = "SELECT f.* FROM files f JOIN files_access a USING (hash) WHERE hash = ?1 AND a.who = ?2";
    let params = [hash.to_string(), who.to_string()];
    Ok(connection.prepare_cached(sql)?.query_row(params, file_row).optional()?)
}

pub(crate) fn add_file(connection: &Connection, file: &StoredFile, now_ms: i64) -> Result<()> {
    connection.execute(
        "INSERT INTO files (hash, size, media_type, touched_at_ms, width, height) VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT DO UPDATE SET touched_at_ms = excluded.touched_at_ms",
        params![file.hash.to_string(), file.size, file.media_type, now_ms, file.pixels.map(|size| size.width),
            file.pixels.map(|size| size.height)],
    )?;
    Ok(())
}

pub(crate) fn touch(connection: &Connection, hash: FileHash, now_ms: i64) -> Result<()> {
    connection
        .execute("UPDATE files SET touched_at_ms = ?2 WHERE hash = ?1", params![hash.to_string(), now_ms])?;
    Ok(())
}

pub(crate) fn give_access(connection: &Connection, hash: FileHash, who: Who) -> Result<()> {
    let sql = "INSERT INTO files_access (hash, who) VALUES (?1, ?2) ON CONFLICT DO NOTHING";
    connection.execute(sql, [hash.to_string(), who.to_string()])?;
    Ok(())
}

pub(crate) fn add_use(connection: &Connection, hash: FileHash, used_by: &str) -> Result<()> {
    let sql = "INSERT INTO files_uses (hash, used_by) VALUES (?1, ?2) ON CONFLICT DO NOTHING";
    connection.execute(sql, [&hash.to_string(), used_by])?;
    Ok(())
}

pub(crate) fn uses_of(connection: &Connection, hash: FileHash) -> Result<Vec<String>> {
    let mut query = connection.prepare_cached("SELECT used_by FROM files_uses WHERE hash = ?1")?;
    let rows = query.query_map([hash.to_string()], |row| row.get(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

pub(crate) fn remove_uses(connection: &Connection, used_by: &str, now_ms: i64) -> Result<()> {
    connection.execute(
        "UPDATE files SET touched_at_ms = ?2 WHERE hash IN (SELECT hash FROM files_uses WHERE used_by = ?1)",
        params![used_by, now_ms],
    )?;
    connection.execute("DELETE FROM files_uses WHERE used_by = ?1", [used_by])?;
    Ok(())
}

/// Everything except this upload.
pub(crate) fn total_without(connection: &Connection, hash: FileHash, who: Who) -> Result<u64> {
    let sql = "SELECT (SELECT coalesce(sum(size), 0) FROM files)
               + (SELECT coalesce(sum(size), 0) FROM files_uploads WHERE hash <> ?1 OR who <> ?2)";
    Ok(connection.query_row(sql, [hash.to_string(), who.to_string()], |row| row.get(0))?)
}

pub(crate) fn save_upload(
    connection: &Connection,
    hash: FileHash,
    who: Who,
    size: u64,
    now_ms: i64,
) -> Result<()> {
    connection.execute(
        "INSERT INTO files_uploads (hash, who, size, touched_at_ms) VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT DO UPDATE SET size = excluded.size, touched_at_ms = excluded.touched_at_ms",
        params![hash.to_string(), who.to_string(), size, now_ms],
    )?;
    Ok(())
}

/// Returns the size of the whole file, or `None` if this upload wasn't started.
pub(crate) fn touch_upload(
    connection: &Connection,
    hash: FileHash,
    who: Who,
    now_ms: i64,
) -> Result<Option<u64>> {
    let sql = "UPDATE files_uploads SET touched_at_ms = ?3 WHERE hash = ?1 AND who = ?2 RETURNING size";
    let params = params![hash.to_string(), who.to_string(), now_ms];
    Ok(connection.query_row(sql, params, |row| row.get(0)).optional()?)
}

pub(crate) fn has_upload(connection: &Connection, hash: &str, who: &str) -> Result<bool> {
    let sql = "SELECT EXISTS (SELECT 1 FROM files_uploads WHERE hash = ?1 AND who = ?2)";
    Ok(connection.query_row(sql, [hash, who], |row| row.get(0))?)
}

pub(crate) fn remove_upload(connection: &Connection, hash: FileHash, who: Who) -> Result<()> {
    let sql = "DELETE FROM files_uploads WHERE hash = ?1 AND who = ?2";
    connection.execute(sql, [hash.to_string(), who.to_string()])?;
    Ok(())
}

/// Forgets files that nothing uses and uploads that nobody continued.
pub(crate) fn remove_untouched_since(connection: &Connection, before_ms: i64) -> Result<()> {
    connection.execute("DELETE FROM files_uploads WHERE touched_at_ms < ?1", [before_ms])?;
    connection.execute(
        "DELETE FROM files WHERE touched_at_ms < ?1
         AND NOT EXISTS (SELECT 1 FROM files_uses u WHERE u.hash = files.hash)",
        [before_ms],
    )?;
    Ok(())
}
