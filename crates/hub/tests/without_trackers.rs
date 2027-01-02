//! A database from when the hub kept tasks and issues in step, and held the keys for that.

use huxflux_store::{Migration, Store};
use reqwest::Method;
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::support::{local_client, start};

/// As it was published. Its checksum is saved in such a database.
const TRACKERS: Migration = Migration {
    feature: "trackers",
    version: 1,
    sql: "CREATE TABLE trackers_connections (
              id TEXT PRIMARY KEY, tracker TEXT NOT NULL, address TEXT, account TEXT, key TEXT NOT NULL,
              settings TEXT NOT NULL, state TEXT NOT NULL
          ) STRICT;
          CREATE TABLE trackers_links (
              task TEXT PRIMARY KEY,
              connection TEXT NOT NULL REFERENCES trackers_connections (id) ON DELETE CASCADE,
              key TEXT NOT NULL, issue TEXT, state TEXT NOT NULL
          ) STRICT;
          CREATE UNIQUE INDEX trackers_links_issue ON trackers_links (connection, issue);
          CREATE TABLE trackers_comments (
              task TEXT NOT NULL REFERENCES trackers_links (task) ON DELETE CASCADE,
              remote TEXT NOT NULL,
              PRIMARY KEY (task, remote)
          ) STRICT;",
};
const KEY: &str = "planted-tracker-key-1234567890";

fn holds_the_key(folder: &std::path::Path) -> bool {
    let files = std::fs::read_dir(folder).unwrap().map(|file| file.unwrap().path());
    files
        .filter(|file| file.is_file())
        .any(|file| std::fs::read(file).unwrap().windows(KEY.len()).any(|part| part == KEY.as_bytes()))
}

#[tokio::test]
async fn an_earlier_database_loses_the_keys_and_keeps_the_links() {
    let folder = tempfile::TempDir::new().unwrap();
    let path = folder.path().join("hub.db");
    let earlier = [&huxflux_tasks::MIGRATIONS[..6], &[TRACKERS]].concat();
    drop(Store::open(&path, &earlier).unwrap());
    let connection = Connection::open(&path).unwrap();
    let id = huxflux_kernel::TaskId::generate().to_string();
    connection
        .execute("INSERT INTO trackers_connections VALUES ('c', 'jira', 'https://a.example', 'me', ?1, '{}', '{}')", [KEY])
        .unwrap();
    connection.execute("INSERT INTO trackers_links VALUES (?1, 'c', 'WEB-1', '1', '{}')", [&id]).unwrap();
    connection.execute("INSERT INTO trackers_comments VALUES (?1, 'r')", [&id]).unwrap();
    let issue = json!({ "key": "WEB-1", "url": "https://a.example/browse/WEB-1", "labels": [] }).to_string();
    let sql = "INSERT INTO tasks (id, title, text, gates, stage, position, created_by, created_at_ms, issue)
               VALUES (?1, 'Fix it', '', '[]', 'open', 1, 'user', 0, ?2)";
    connection.execute(sql, [&id, &issue]).unwrap();
    drop(connection);
    assert!(holds_the_key(folder.path()));

    let hub = start(folder.path().into()).await;
    let client = local_client(&hub, &folder).await;
    assert!(!holds_the_key(folder.path()), "also not in a part of the file that isn't used any more");
    let task = client.get(&format!("/v1/tasks/{id}")).await.1;
    let link = json!({ "url": "https://a.example/browse/WEB-1", "kind": "jira", "id": "WEB-1" });
    assert_eq!((&task["title"], &task["link"]), (&json!("Fix it"), &link));
    let (gone, _) = client.send(Method::GET, "/v1/trackers", &Value::Null).await;
    assert_eq!(gone, 404);
    hub.end().await;
    let left = "SELECT (SELECT count(*) FROM sqlite_schema WHERE name LIKE 'trackers%')
                     + (SELECT count(*) FROM migrations WHERE feature = 'trackers')";
    let left: i64 = Connection::open(&path).unwrap().query_row(left, [], |row| row.get(0)).unwrap();
    assert_eq!(left, 0);
    start(folder.path().into()).await.end().await;
}
