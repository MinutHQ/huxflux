//! The earlier data is only read, only in versions that are known, and only while nobody else uses it.

use crate::support::{AT, Earlier, World, migrations};
use serde_json::json;
use tokio::{io::AsyncWriteExt, net::TcpListener};

#[tokio::test]
async fn nothing_in_its_folder_changes() {
    let (world, earlier) = (World::new().await, Earlier::new());
    earlier.repository("app", json!({}));
    earlier.agent("one", "app", json!({}));
    earlier.clone_at("data/workspaces/app/one");
    earlier.message("one", "user", "Only in the log until now", 1, json!({}));
    let before = earlier.everything();
    assert!(before.keys().any(|path| path.ends_with("huxflux.db-wal")));
    world.preview(&earlier).await.unwrap();
    world.import(&earlier).await;
    assert_eq!(earlier.everything(), before);
    let said = world.said(world.agent("one").await.id).await;
    assert_eq!(said[0].1["text"], "Only in the log until now");
    let copies = tokio::fs::read_dir(&world.copies.folder).await.unwrap().next_entry().await.unwrap();
    assert!(copies.is_none(), "a copy is removed at once");
}

#[tokio::test]
async fn only_known_versions_are_read() {
    let world = World::new().await;
    for (version, expected) in [(39, Err("too_old")), (40, Ok(1)), (41, Ok(1))] {
        let earlier = Earlier::at(version);
        earlier.repository("app", json!({}));
        earlier.agent("one", "app", json!({}));
        let found = world.preview(&earlier).await.map(|preview| preview.new.conversations);
        assert_eq!(found, expected, "{version}");
    }
    let earlier = Earlier::new();
    earlier.run("UPDATE schema_version SET version = 42");
    assert_eq!(world.preview(&earlier).await.unwrap_err(), "too_new");
}

/// If this fails, look at what the new migration changes, and then raise `NEWEST`.
#[test]
fn the_newest_version_is_the_one_that_the_earlier_source_has() {
    let migrations = migrations();
    assert_eq!(migrations.last().map(|(version, _)| *version), Some(41));
    assert_eq!(migrations.len(), 41);
}

#[tokio::test]
async fn other_files_are_refused() {
    let (world, earlier) = (World::new().await, Earlier::new());
    earlier.run("DROP TABLE tool_calls");
    assert_eq!(world.preview(&earlier).await.unwrap_err(), "not_earlier_data");
    drop(earlier.database);
    let database = earlier.folder.path().join("data/huxflux.db");
    tokio::fs::write(&database, AT.repeat(1000)).await.unwrap();
    _ = tokio::fs::remove_file(database.with_extension("db-wal")).await;
    let new = |folder: &std::path::Path| huxflux_importer::NewImport {
        folder: folder.to_str().unwrap().into(),
        machine: world.machine,
    };
    let look = async |folder: &std::path::Path| {
        let new = new(folder);
        let found = huxflux_importer::preview(&world.hub.store, &world.hosts, &world.copies, &new).await;
        found.unwrap_err().code()
    };
    assert_eq!(look(database.parent().unwrap()).await, "damaged");
    assert_eq!(look(earlier.folder.path()).await, "no_earlier_data");
}

/// Answers every request like the earlier version, or like something else.
async fn answering(body: &'static str) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let mut request = [0; 1024];
            _ = tokio::io::AsyncReadExt::read(&mut stream, &mut request).await;
            let length = body.len();
            let answer =
                format!("HTTP/1.1 200 OK\r\ncontent-length: {length}\r\nconnection: close\r\n\r\n{body}");
            _ = stream.write_all(answer.as_bytes()).await;
        }
    });
    port
}

#[tokio::test]
async fn it_refuses_while_the_earlier_version_runs() {
    let mut world = World::new().await;
    let running = answering(r#"{"status":"ok","version":"0.3.5"}"#).await;
    let other = answering(r#"{"status":"ok"}"#).await;
    for (file, content) in [
        ("server.port", running.to_string()),
        ("connection.json", format!(r#"{{"port":{running}}}"#)),
        ("config.json", format!(r#"{{"port":{}}}"#, running - 3)),
    ] {
        let earlier = Earlier::new();
        tokio::fs::write(earlier.data().join(file), content).await.unwrap();
        assert_eq!(world.preview(&earlier).await.unwrap_err(), "earlier_is_running", "{file}");
        let last = world.import(&earlier).await;
        assert!(last.problem.unwrap().contains("Stop it first"), "{file}");
    }
    let earlier = Earlier::new();
    tokio::fs::write(earlier.data().join("server.port"), other.to_string()).await.unwrap();
    assert!(world.preview(&earlier).await.is_ok(), "another program may use its port");
    world.copies.ports.0.push(running);
    assert_eq!(world.preview(&earlier).await.unwrap_err(), "earlier_is_running");
}
