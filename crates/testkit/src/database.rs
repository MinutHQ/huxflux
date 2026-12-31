//! Migrating a database is most of the work of a small test, so each test program does it once and then copies it.
#![expect(clippy::disallowed_methods, reason = "opening a database blocks anyway")]

use std::{
    fs,
    path::{Path, PathBuf},
};

use huxflux_store::{Clock, Migration, Store, StoreService};
use rusqlite::Connection;
use sha2::{Digest, Sha256};

/// The same as `Store::open_with_clock` for a new database.
pub fn new_store(path: &Path, migrations: &[Migration], clock: Clock) -> (Store, StoreService) {
    let mut hash = Sha256::new();
    for Migration { feature, version, sql } in migrations {
        hash.update(format!("{feature} {version} {sql}\0"));
    }
    let name = format!("{:x}", hash.finalize());
    if !copy_kept(&name, path) {
        drop(Store::open(path, migrations).unwrap());
        keep(&name, path);
    }
    Store::open_with_clock(path, migrations, clock).unwrap()
}

/// Copies the database that this test program kept under this name, if there is one.
pub fn copy_kept(name: &str, to: &Path) -> bool {
    let (program, kept) = files(name);
    let written = |file: &Path| fs::metadata(file).and_then(|about| about.modified());
    // An earlier version of the program may have made it differently.
    let is_right = written(&kept).is_ok_and(|kept| kept > written(&program).unwrap());
    if is_right {
        fs::copy(kept, to).unwrap();
    }
    is_right
}

/// Keeps a closed database without its key, so that each copy gets its own.
pub fn keep(name: &str, database: &Path) {
    assert!(!database.with_extension("db-wal").exists(), "not everything is in this file");
    let (program, kept) = files(name);
    let folder = tempfile::tempdir_in(program.parent().unwrap()).unwrap();
    let copy = folder.path().join("copy.db");
    fs::copy(database, &copy).unwrap();
    let connection = Connection::open(&copy).unwrap();
    connection.execute("DELETE FROM vault", []).unwrap();
    connection.close().unwrap();
    // Other tests may do the same at this moment, and each must find a whole one.
    fs::rename(copy, kept).unwrap();
}

/// This program, and a file next to it.
fn files(name: &str) -> (PathBuf, PathBuf) {
    let program = std::env::current_exe().unwrap();
    let kept = program.with_extension(format!("{name}.db"));
    (program, kept)
}
