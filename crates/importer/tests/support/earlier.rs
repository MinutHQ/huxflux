//! Made-up data of the earlier version, in a database that its own migrations made.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::SystemTime,
};

use rusqlite::{Connection, params};
use serde_json::{Value, json};
use tempfile::TempDir;

pub(crate) const AT: &str = "2025-03-01T10:00:00.000Z";

/// Each version with its SQL, from the source of the earlier version.
pub(crate) fn migrations() -> Vec<(i64, String)> {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../apps/server/src/db/index.ts");
    let source = fs::read_to_string(source).unwrap();
    let mut parts = source.split("\n    version: ");
    parts.next();
    let migration = |part: &str| {
        let version = part.split(',').next().unwrap().parse().unwrap();
        (version, part.split('`').nth(1).unwrap().to_owned())
    };
    parts.map(migration).collect()
}

pub(crate) struct Earlier {
    pub(crate) folder: TempDir,
    pub(crate) database: Connection,
}

impl Earlier {
    pub(crate) fn new() -> Self {
        Self::at(i64::MAX)
    }

    /// Only with the migrations up to this version.
    pub(crate) fn at(newest: i64) -> Self {
        let folder = TempDir::new().unwrap();
        fs::create_dir(folder.path().join("data")).unwrap();
        let database = Connection::open(folder.path().join("data/huxflux.db")).unwrap();
        database
            .execute_batch(
                "PRAGMA journal_mode = WAL; CREATE TABLE schema_version (version INTEGER NOT NULL)",
            )
            .unwrap();
        database.execute("INSERT INTO schema_version VALUES (0)", []).unwrap();
        for (version, sql) in migrations().into_iter().filter(|(version, _)| *version <= newest) {
            // As the earlier version does, for columns that the first migration has by now.
            if let Err(error) = database.execute_batch(&sql) {
                assert!(error.to_string().contains("duplicate column"), "{version}: {error}");
            }
            database.execute("UPDATE schema_version SET version = ?1", [version]).unwrap();
        }
        database.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
        Self { folder, database }
    }

    pub(crate) fn data(&self) -> PathBuf {
        self.folder.path().join("data")
    }

    /// Makes a folder that looks like a clone or a worktree.
    pub(crate) fn clone_at(&self, name: &str) -> String {
        let folder = self.folder.path().join(name);
        fs::create_dir_all(folder.join(".git")).unwrap();
        folder.to_str().unwrap().into()
    }

    pub(crate) fn insert(&self, table: &str, values: &Value) {
        let values = values.as_object().unwrap();
        let columns: Vec<_> = values.keys().map(String::as_str).collect();
        let marks: Vec<_> = (1..=values.len()).map(|number| format!("?{number}")).collect();
        let sql = format!("INSERT INTO {table} ({}) VALUES ({})", columns.join(", "), marks.join(", "));
        let values = values.values().map(|value| match value {
            Value::Null => rusqlite::types::Value::Null,
            Value::Number(number) => number.as_i64().unwrap().into(),
            Value::String(text) => text.clone().into(),
            other => other.to_string().into(),
        });
        self.database.prepare_cached(&sql).unwrap().execute(rusqlite::params_from_iter(values)).unwrap();
    }

    /// Returns its folder.
    pub(crate) fn repository(&self, id: &str, more: Value) -> String {
        let folder = self.clone_at(id);
        let worktrees = self.folder.path().join("data/workspaces").join(id);
        let base = json!({
            "id": id, "name": id, "path": folder, "workspaces_path": worktrees.to_str().unwrap(),
            "created_at": AT,
        });
        self.insert("repos", &merged(base, more));
        folder
    }

    /// Returns the folder of its worktree, which is not made.
    pub(crate) fn agent(&self, id: &str, repository: &str, more: Value) -> String {
        let base = json!({
            "id": id, "repo_id": repository, "title": id, "status": "in-progress", "branch": format!("me/{id}"),
            "location": id, "created_at": AT, "updated_at": AT,
        });
        self.insert("agents", &merged(base, more));
        self.folder.path().join("data/workspaces").join(repository).join(id).to_str().unwrap().into()
    }

    /// `at` is the minute.
    pub(crate) fn message(&self, agent: &str, role: &str, text: &str, at: u32, more: Value) -> String {
        let id = format!("{agent}-{at}");
        let base = json!({
            "id": id, "agent_id": agent, "role": role, "content": text, "timestamp": "10:00",
            "created_at": format!("2025-03-01T{:02}:{:02}:00.000Z", 10 + at / 60, at % 60),
        });
        self.insert("messages", &merged(base, more));
        id
    }

    pub(crate) fn call(&self, message: &str, order: u32, more: Value) {
        let base = json!({
            "id": format!("{message}/{order}"), "message_id": message, "tool": "Bash", "args": "{}",
            "order_idx": order,
        });
        self.insert("tool_calls", &merged(base, more));
    }

    pub(crate) fn task(&self, id: &str, more: Value) {
        let base = json!({ "id": id, "title": id, "created_at": AT, "updated_at": AT });
        self.insert("tasks", &merged(base, more));
    }

    pub(crate) fn run(&self, sql: &str) {
        self.database.execute(sql, params![]).unwrap();
    }

    /// Every file below it with its size and time, to see that nothing changed.
    pub(crate) fn everything(&self) -> BTreeMap<PathBuf, (u64, SystemTime)> {
        let (mut all, mut left) = (BTreeMap::new(), vec![self.folder.path().to_owned()]);
        while let Some(folder) = left.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let (path, found) = entry.map(|entry| (entry.path(), entry.metadata().unwrap())).unwrap();
                all.insert(path.clone(), (found.len(), found.modified().unwrap()));
                if found.is_dir() {
                    left.push(path);
                }
            }
        }
        all
    }
}

fn merged(mut base: Value, more: Value) -> Value {
    if let Value::Object(more) = more {
        base.as_object_mut().unwrap().extend(more);
    }
    base
}
