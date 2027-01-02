//! The store through its public surface, on a real database file.

#![expect(clippy::unwrap_used, clippy::panic, reason = "a failed test should stop here")]

use std::{path::Path, time::Duration};

use huxflux_kernel::{Error, Result, Supervisor};
use huxflux_store::{
    Migration, NewEvent, Replay, Store, Tx, copy_database, current_seq, events_about, go_back_to,
};
use rusqlite::StatementStatus;
use tempfile::TempDir;
use tokio::{sync::oneshot, task::JoinHandle};

const NOTES: Migration =
    Migration { feature: "notes", version: 1, sql: "CREATE TABLE notes (text TEXT NOT NULL UNIQUE) STRICT;" };

struct Running {
    store: Store,
    stop: oneshot::Sender<()>,
    supervisor: JoinHandle<anyhow::Result<()>>,
}

fn start(directory: &Path) -> Running {
    let (store, service) = Store::open(&directory.join("hub.db"), &[NOTES]).unwrap();
    let (stop, stopped) = oneshot::channel::<()>();
    let supervisor = Supervisor::new(Duration::from_secs(5)).with(service);
    let supervisor = tokio::spawn(supervisor.run(async { stopped.await.unwrap() }));
    Running { store, stop, supervisor }
}

fn add(tx: &mut Tx<'_>, text: &str) -> Result<()> {
    tx.connection().execute("INSERT INTO notes (text) VALUES (?1)", [text])?;
    let data = serde_json::json!({ "text": text });
    tx.publish(NewEvent { topic: "notes".into(), kind: "note.added".into(), actor: None, data })
}

async fn notes(store: &Store) -> Vec<String> {
    let read = |connection: &rusqlite::Connection| {
        let mut statement = connection.prepare("SELECT text FROM notes ORDER BY text")?;
        let rows = statement.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    };
    store.read(read).await.unwrap()
}

async fn replayed(store: &Store, seen: u64) -> Vec<u64> {
    match store.events_after(seen, 1000).await.unwrap() {
        Replay::Events(events) => events.iter().map(|event| event.seq).collect(),
        Replay::Reset => panic!("unexpected reset"),
    }
}

#[tokio::test]
async fn a_failed_write_leaves_no_data_and_no_event() {
    let directory = TempDir::new().unwrap();
    let Running { store, .. } = start(directory.path());
    let mut live = store.subscribe();

    let failed = store.write(|tx| {
        add(tx, "undone")?;
        Err::<(), _>(Error::invalid("no", "no"))
    });
    let panicked = store.write(|tx| {
        add(tx, "undone too")?;
        panic!("bug");
        #[expect(unreachable_code, reason = "gives the closure its type")]
        Ok(())
    });
    let saved = store.write(|tx| add(tx, "kept"));
    let (failed, panicked, saved) = tokio::join!(failed, panicked, saved);

    assert_eq!(failed.unwrap_err().code(), "no");
    assert_eq!(panicked.unwrap_err().code(), "internal");
    saved.unwrap();
    assert_eq!(notes(&store).await, ["kept"]);
    assert_eq!(live.recv().await.unwrap().data["text"], "kept");
    assert!(live.try_recv().is_err());
}

#[tokio::test]
async fn concurrent_writes_are_all_saved_and_numbered_in_order() {
    let directory = TempDir::new().unwrap();
    let Running { store, .. } = start(directory.path());
    let mut live = store.subscribe();
    let writes: Vec<_> = (0..500)
        .map(|i| {
            let store = store.clone();
            tokio::spawn(async move { store.write(move |tx| add(tx, &i.to_string())).await })
        })
        .collect();
    for write in writes {
        write.await.unwrap().unwrap();
    }

    assert_eq!(notes(&store).await.len(), 500);
    let expected: Vec<u64> = (1..=500).collect();
    assert_eq!(replayed(&store, 0).await, expected);
    for seq in expected {
        assert_eq!(live.recv().await.unwrap().seq, seq);
    }
    assert_eq!(store.read(current_seq).await.unwrap(), 500);
}

#[tokio::test]
async fn stopping_saves_what_was_queued_and_a_restart_continues() {
    let directory = TempDir::new().unwrap();
    let Running { store, stop, supervisor } = start(directory.path());
    let queued: Vec<_> = (0..100)
        .map(|i| {
            let store = store.clone();
            tokio::spawn(async move { store.write(move |tx| add(tx, &i.to_string())).await })
        })
        .collect();
    tokio::task::yield_now().await;
    stop.send(()).unwrap();
    supervisor.await.unwrap().unwrap();
    let mut saved = 0;
    for write in queued {
        match write.await.unwrap() {
            Ok(()) => saved += 1,
            Err(error) => assert_eq!(error.code(), "stopping"),
        }
    }
    assert_eq!(store.write(|tx| add(tx, "late")).await.unwrap_err().code(), "stopping");

    let Running { store, .. } = start(directory.path());
    assert_eq!(notes(&store).await.len(), saved, "every confirmed write, and no other, survives");
    store.write(|tx| add(tx, "after restart")).await.unwrap();
    assert_eq!(replayed(&store, 0).await.len(), saved + 1);
}

#[tokio::test]
async fn a_client_that_missed_pruned_events_is_told_to_reset() {
    let directory = TempDir::new().unwrap();
    let Running { store, .. } = start(directory.path());
    for text in ["a", "b", "c"] {
        store.write(move |tx| add(tx, text)).await.unwrap();
    }
    assert_eq!(replayed(&store, 1).await, [2, 3]);
    assert_eq!(store.events_after(9, 10).await.unwrap(), Replay::Reset);

    assert_eq!(store.prune_events(i64::MAX).await.unwrap(), 3);
    assert_eq!(store.events_after(1, 10).await.unwrap(), Replay::Reset);
    assert_eq!(store.events_after(3, 10).await.unwrap(), Replay::Events(Vec::new()));

    store.write(|tx| add(tx, "d")).await.unwrap();
    assert_eq!(replayed(&store, 3).await, [4], "numbers are never reused");
}

#[tokio::test]
async fn events_about_one_thing_have_the_same_numbers_and_the_same_limits() {
    let directory = TempDir::new().unwrap();
    let Running { store, .. } = start(directory.path());
    for topic in ["a", "b", "a", "b", "a"] {
        let new =
            NewEvent { topic: topic.into(), kind: "x".into(), actor: None, data: serde_json::Value::Null };
        store.write(move |tx| tx.publish(new)).await.unwrap();
    }
    let about = async |seen, limit| store.read(move |tx| events_about(tx, "a", seen, limit)).await.unwrap();
    let Replay::Events(found) = about(1, 1).await else { panic!("unexpected reset") };
    assert_eq!(found.iter().map(|event| event.seq).collect::<Vec<_>>(), [3]);
    assert_eq!(about(9, 1).await, Replay::Reset);
    store.prune_events(i64::MAX).await.unwrap();
    assert_eq!(about(4, 1).await, Replay::Reset, "one of the others is missing, but it can't know that");
}

/// Reading a statement takes longer than running it.
#[tokio::test]
async fn sqlite_reads_each_statement_only_once() {
    let directory = TempDir::new().unwrap();
    let Running { store, .. } = start(directory.path());
    let read = |connection: &rusqlite::Connection| {
        // For each new value, SQLite could look again at whether this fits.
        connection.execute("CREATE INDEX IF NOT EXISTS some ON notes (text) WHERE text > 'a'", []).ok();
        let mut again = 0;
        for text in ["a", "b", "c"] {
            for number in 0..100 {
                let sql = format!("SELECT {number} FROM notes WHERE text > ?1");
                let mut statement = connection.prepare_cached(&sql)?;
                let is_kept = statement.get_status(StatementStatus::Run) > 0;
                statement.exists([text])?;
                let is_read = statement.get_status(StatementStatus::RePrepare) > 0;
                again += u32::from((!is_kept && text != "a") || is_read);
            }
        }
        Ok(again)
    };
    assert_eq!(store.write(move |tx| read(tx.connection())).await.unwrap(), 0);
    assert_eq!(store.read(read).await.unwrap(), 0);
}

#[tokio::test]
async fn an_edited_migration_is_refused() {
    let directory = TempDir::new().unwrap();
    let path = directory.path().join("hub.db");
    drop(Store::open(&path, &[NOTES]).unwrap());
    let edited = Migration { sql: "CREATE TABLE notes (body TEXT) STRICT;", ..NOTES };
    let error = Store::open(&path, &[edited]).err().unwrap();
    assert_eq!(format!("{error:#}"), "migration notes 1: was changed after it had been applied");
}

#[tokio::test]
async fn what_was_deleted_is_gone_from_the_files() {
    let directory = TempDir::new().unwrap();
    let running = start(directory.path());
    let planted = "planted-0123456789".repeat(400);
    let secret = planted.clone();
    let sql = "INSERT INTO notes (text) VALUES (?1)";
    running.store.write(move |tx| Ok(tx.connection().execute(sql, [secret])?)).await.unwrap();
    let sql = "DELETE FROM notes";
    running.store.write(move |tx| Ok(tx.connection().execute(sql, [])?)).await.unwrap();
    let Running { stop, supervisor, .. } = running;
    stop.send(()).unwrap();
    supervisor.await.unwrap().unwrap();
    let mut files = tokio::fs::read_dir(directory.path()).await.unwrap();
    while let Some(file) = files.next_entry().await.unwrap() {
        let bytes = tokio::fs::read(file.path()).await.unwrap();
        assert!(!bytes.windows(18).any(|part| part == b"planted-0123456789"));
    }
}

const LATER: Migration = Migration {
    feature: "notes",
    version: 2,
    sql: "ALTER TABLE notes RENAME TO thoughts; INSERT INTO thoughts VALUES ('from the new version');",
};

/// A version that only fixes something must not cost what the user did while it was tried.
#[tokio::test]
async fn going_back_undoes_only_a_change_of_the_tables() {
    for (later, expected) in [(None, vec!["before", "during"]), (Some(LATER), vec!["before"])] {
        let directory = tempfile::tempdir().unwrap();
        let (path, copy) = (directory.path().join("hub.db"), directory.path().join("before.db"));
        let old = start(directory.path());
        old.store.write(|tx| add(tx, "before")).await.unwrap();
        old.stop.send(()).unwrap();
        old.supervisor.await.unwrap().unwrap();
        drop(old.store);
        copy_database(&path, &copy).unwrap();
        if let Some(later) = later {
            drop(Store::open(&path, &[NOTES, later]).unwrap());
        } else {
            let new = start(directory.path());
            new.store.write(|tx| add(tx, "during")).await.unwrap();
            new.stop.send(()).unwrap();
            new.supervisor.await.unwrap().unwrap();
        }
        go_back_to(&copy, &path).unwrap();
        assert!(!copy.exists());
        let again = start(directory.path());
        assert_eq!(notes(&again.store).await, expected);
        go_back_to(&copy, &path).unwrap();
    }
}

#[tokio::test]
async fn going_back_works_if_the_new_version_broke_the_database() {
    let directory = tempfile::tempdir().unwrap();
    let (path, copy) = (directory.path().join("hub.db"), directory.path().join("before.db"));
    drop(Store::open(&path, &[NOTES]).unwrap());
    copy_database(&path, &copy).unwrap();
    tokio::fs::write(&path, "broken").await.unwrap();
    tokio::fs::write(directory.path().join("hub.db-wal"), "broken").await.unwrap();
    go_back_to(&copy, &path).unwrap();
    assert_eq!(notes(&start(directory.path()).store).await, [""; 0]);
}
