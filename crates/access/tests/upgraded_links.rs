//! Systems could be linked once. A database from then still opens, and their bots are connections.

use std::time::Duration;

use crate::support::some_rights;
use huxflux_access::{MIGRATIONS, bot_author, rights};
use huxflux_kernel::{ConnectionId, FileHash, Result, Supervisor};
use huxflux_store::{Migration, Store};
use rusqlite::{Connection, params};
use tempfile::TempDir;

async fn open<T: Send + 'static>(
    folder: &TempDir,
    migrations: &[Migration],
    work: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
) -> T {
    let (store, service) = Store::open(&folder.path().join("hub.db"), migrations).unwrap();
    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let running = tokio::spawn(Supervisor::new(Duration::from_secs(5)).with(service).run(async {
        stopped.await.ok();
    }));
    let done = store.write(move |tx| work(tx.connection())).await.unwrap();
    stop.send(()).unwrap();
    running.await.unwrap().unwrap();
    done
}

#[tokio::test]
async fn a_bot_of_a_link_stays_with_its_key_and_picture() {
    let folder = TempDir::new().unwrap();
    let (id, picture, given) = (ConnectionId::generate(), FileHash::of(b"picture"), some_rights());
    let saved = serde_json::to_string(&given).unwrap();
    let before: Vec<_> = MIGRATIONS.iter().filter(|one| one.version < 6).copied().collect();
    open(&folder, &before, move |connection| {
        connection.execute(
            "INSERT INTO access_connections (id, name, token_hash, rights, created_at_ms)
             VALUES (?1, 'Helper', 'x', ?2, 1)",
            params![id.to_string(), saved],
        )?;
        connection.execute("INSERT INTO access_links VALUES ('lnk_1', 'Northwind', 'me', 'Me', 1)", [])?;
        connection.execute(
            "INSERT INTO access_bots VALUES (?1, 'lnk_1', 'Northwind', 'helper', '', ?2, '{}')",
            params![id.to_string(), picture.to_string()],
        )?;
        connection.execute_batch(
            "CREATE TABLE links_systems (link TEXT PRIMARY KEY, token TEXT);
             CREATE TABLE links_bots (bot TEXT PRIMARY KEY, link TEXT REFERENCES links_systems (link));
             INSERT INTO links_systems VALUES ('lnk_1', 'secret');
             INSERT INTO links_bots VALUES ('b', 'lnk_1');",
        )?;
        Ok(())
    })
    .await;
    open(&folder, MIGRATIONS, move |connection| {
        assert_eq!(rights(connection, id)?, given);
        assert_eq!(bot_author(connection, id)?.picture, Some(picture));
        let sql = "SELECT count(*) FROM sqlite_schema WHERE name LIKE 'links_%' OR name LIKE 'access_links%'";
        assert_eq!(connection.query_row(sql, [], |row| row.get::<_, i64>(0))?, 0);
        Ok(())
    })
    .await;
}
