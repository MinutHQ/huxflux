//! Encrypts what nobody may read from a copy of the database. The key is in a file next to it.
#![expect(clippy::disallowed_methods, reason = "opening a database blocks anyway, and nothing else runs yet")]

use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    sync::Arc,
};

use anyhow::{Context, bail, ensure};
use aws_lc_rs::{
    aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey},
    hmac::{HMAC_SHA256, Key, sign},
};
use base64::{Engine, prelude::BASE64_STANDARD};
use huxflux_kernel::random;
use rusqlite::{Connection, OptionalExtension, functions::FunctionFlags};

const TABLE: &str = "CREATE TABLE IF NOT EXISTS vault (
    only_one INTEGER PRIMARY KEY CHECK (only_one = 1),
    -- Tells whether a key belongs to this database, without giving it away.
    belongs_to TEXT NOT NULL
) STRICT;";

const HOW: &str = "Put it back, such as from a copy of the hub's folder. If it is lost, run \
                   `huxflux forget-secrets`: that deletes the saved passwords and keys, and nothing else.";

pub(crate) struct Vault {
    seals: LessSafeKey,
    marks: Key,
}

/// Next to the database, so that both move together. A copy of the database alone gives nothing away.
pub(crate) fn key_file(database: &Path) -> PathBuf {
    database.with_extension("key")
}

impl Vault {
    /// Makes a key the first time. Fails if the database belongs to another one, because then nothing could be read.
    pub(crate) fn open(connection: &Connection, database: &Path) -> anyhow::Result<Arc<Self>> {
        let belongs_to = Self::belongs_to(connection)?;
        let file = key_file(database);
        let vault = match (read(&file)?, belongs_to) {
            (Some(key), Some(belongs_to)) => {
                let vault = Self::new(&key)?;
                ensure!(
                    vault.check() == belongs_to,
                    "{} isn't the key of the saved passwords. {HOW}",
                    file.display()
                );
                vault
            }
            (None, Some(_)) => bail!("{}, the key of the saved passwords, is missing. {HOW}", file.display()),
            (Some(key), None) => Self::belonging(connection, &key)?,
            (None, None) => Self::belonging(connection, &make(&file)?)?,
        };
        Ok(Arc::new(vault))
    }

    /// Everything that was encrypted until now is lost. The old key stays in a file, in case that was a mistake.
    pub(crate) fn begin_again(connection: &Connection, database: &Path) -> anyhow::Result<Arc<Self>> {
        let file = key_file(database);
        let belongs_to = Self::belongs_to(connection)?;
        let belongs_to =
            belongs_to.context("nothing is encrypted yet, so nothing is lost. Start as usual")?;
        if let Ok(Some(key)) = read(&file) {
            let fits = Self::new(&key)?.check() == belongs_to;
            ensure!(!fits, "{} is the right key, so nothing is lost. Start as usual", file.display());
        }
        let old = file.with_extension("key.old");
        let moved = if old.exists() { fs::remove_file(&file) } else { fs::rename(&file, &old) };
        match moved {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        connection.execute("DELETE FROM vault", [])?;
        Ok(Arc::new(Self::belonging(connection, &make(&file)?)?))
    }

    fn belongs_to(connection: &Connection) -> anyhow::Result<Option<String>> {
        connection.execute_batch(TABLE)?;
        Ok(connection.query_row("SELECT belongs_to FROM vault", [], |row| row.get(0)).optional()?)
    }

    fn belonging(connection: &Connection, key: &[u8; 32]) -> anyhow::Result<Self> {
        let vault = Self::new(key)?;
        connection.execute("INSERT INTO vault (only_one, belongs_to) VALUES (1, ?1)", [vault.check()])?;
        Ok(vault)
    }

    pub(crate) fn new(key: &[u8; 32]) -> anyhow::Result<Self> {
        let derive = |purpose: &[u8]| sign(&Key::new(HMAC_SHA256, key), purpose);
        let seals = UnboundKey::new(&AES_256_GCM, derive(b"seals").as_ref()).context("make a key")?;
        Ok(Self { seals: LessSafeKey::new(seals), marks: Key::new(HMAC_SHA256, derive(b"marks").as_ref()) })
    }

    fn check(&self) -> String {
        self.mark("check")
    }

    /// Lets every statement on this connection use `seal(text, place)`, `unseal(text, place)` and `mark(text)`.
    pub(crate) fn help(self: &Arc<Self>, connection: &Connection) -> rusqlite::Result<()> {
        let flags = FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DIRECTONLY;
        let broken = |error: std::io::Error| rusqlite::Error::UserFunctionError(error.into());
        let vault = Arc::clone(self);
        connection.create_scalar_function("seal", 2, flags, move |given| {
            let (text, place): (Option<String>, String) = (given.get(0)?, given.get(1)?);
            text.map(|text| vault.seal(&text, &place)).transpose().map_err(broken)
        })?;
        let vault = Arc::clone(self);
        connection.create_scalar_function("unseal", 2, flags, move |given| {
            let (text, place): (Option<String>, String) = (given.get(0)?, given.get(1)?);
            text.map(|text| vault.unseal(&text, &place)).transpose().map_err(broken)
        })?;
        let vault = Arc::clone(self);
        connection
            .create_scalar_function("mark", 1, flags, move |given| Ok(vault.mark(&given.get::<String>(0)?)))
    }

    /// `place` keeps it from being moved to another row.
    pub(crate) fn seal(&self, text: &str, place: &str) -> std::io::Result<String> {
        let nonce: [u8; NONCE_LEN] = random().map_err(|_| failed("random numbers are missing"))?;
        let mut sealed = text.as_bytes().to_vec();
        self.seals
            .seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(place), &mut sealed)
            .map_err(|_| failed("it can't be encrypted"))?;
        Ok(BASE64_STANDARD.encode([nonce.as_slice(), &sealed].concat()))
    }

    pub(crate) fn unseal(&self, text: &str, place: &str) -> std::io::Result<String> {
        let wrong = || failed("it was not saved here with this key");
        let bytes = BASE64_STANDARD.decode(text).map_err(|_| wrong())?;
        let (nonce, sealed) = bytes.split_at_checked(NONCE_LEN).ok_or_else(wrong)?;
        let (nonce, mut sealed) =
            (Nonce::try_assume_unique_for_key(nonce).map_err(|_| wrong())?, sealed.to_vec());
        let text = self.seals.open_in_place(nonce, Aad::from(place), &mut sealed).map_err(|_| wrong())?;
        String::from_utf8(text.to_vec()).map_err(|_| wrong())
    }

    /// The same for the same text. Without the key, nobody can find out the text by trying.
    fn mark(&self, text: &str) -> String {
        BASE64_STANDARD.encode(sign(&self.marks, text.as_bytes()))
    }
}

/// Says nothing about the text.
fn failed(why: &str) -> std::io::Error {
    std::io::Error::other(format!("a saved secret can't be used: {why}"))
}

pub(crate) fn read(file: &Path) -> anyhow::Result<Option<[u8; 32]>> {
    let text = match fs::read_to_string(file) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        read => read.with_context(|| format!("read {}", file.display()))?,
    };
    let key = BASE64_STANDARD.decode(text.trim()).ok().and_then(|key| key.try_into().ok());
    let key = key.with_context(|| format!("{} isn't a key. {HOW}", file.display()))?;
    #[cfg(unix)]
    fs::set_permissions(file, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    Ok(Some(key))
}

/// A new one that only this user can read.
pub(crate) fn private_file(file: &Path) -> std::io::Result<fs::File> {
    let mut options = OpenOptions::new();
    options.create_new(true).write(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(file)
}

/// Saved before anything is encrypted with it. Only this user can read it.
pub(crate) fn make(file: &Path) -> anyhow::Result<[u8; 32]> {
    let key: [u8; 32] = random().map_err(|error| anyhow::anyhow!("{error}"))?;
    let mut saved = private_file(file).with_context(|| format!("write {}", file.display()))?;
    saved.write_all(BASE64_STANDARD.encode(key).as_bytes())?;
    saved.sync_all()?;
    #[cfg(unix)]
    if let Some(folder) = file.parent() {
        fs::File::open(if folder.as_os_str().is_empty() { Path::new(".") } else { folder })?.sync_all()?;
    }
    Ok(key)
}

#[cfg(test)]
mod tests {
    use tempfile::TempDir;

    use super::*;

    fn opened(database: &Path) -> anyhow::Result<Connection> {
        let connection = Connection::open(database)?;
        Vault::open(&connection, database)?.help(&connection)?;
        Ok(connection)
    }

    fn asked(connection: &Connection, sql: &str) -> rusqlite::Result<String> {
        connection.query_row(sql, [], |row| row.get(0))
    }

    /// With one secret in it.
    fn in_use(folder: &Path) -> PathBuf {
        let database = folder.join("hub.db");
        let connection = opened(&database).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE kept (place TEXT, secret TEXT); INSERT INTO kept VALUES ('a', seal('planted', 'a'));",
            )
            .unwrap();
        database
    }

    const READ: &str = "SELECT unseal(secret, place) FROM kept";

    #[test]
    fn a_secret_can_be_read_only_with_the_key_and_in_its_place() {
        let folder = TempDir::new().unwrap();
        let connection = opened(&in_use(folder.path())).unwrap();
        assert_eq!(asked(&connection, READ).unwrap(), "planted");
        let saved = asked(&connection, "SELECT secret FROM kept").unwrap();
        assert!(!saved.contains("planted"));
        assert_ne!(asked(&connection, "SELECT seal('planted', 'a')").unwrap(), saved, "never the same twice");
        connection.execute("UPDATE kept SET place = 'b'", []).unwrap();
        let error = asked(&connection, READ).unwrap_err().to_string();
        assert!(error.contains("was not saved here") && !error.contains("planted"), "{error}");
        connection.execute("UPDATE kept SET place = 'a', secret = 'planted'", []).unwrap();
        let error = asked(&connection, READ).unwrap_err().to_string();
        assert!(!error.contains("planted"), "{error}");
        let nothing: Option<String> =
            connection.query_row("SELECT unseal(seal(NULL, 'a'), 'a')", [], |row| row.get(0)).unwrap();
        assert_eq!(nothing, None);
    }

    #[test]
    fn a_mark_is_always_the_same_and_belongs_to_the_key() {
        let (folder, other) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let mark =
            |folder: &Path| asked(&opened(&folder.join("hub.db")).unwrap(), "SELECT mark('x')").unwrap();
        assert_eq!(mark(folder.path()), mark(folder.path()));
        assert_ne!(mark(folder.path()), mark(other.path()));
    }

    #[cfg(unix)]
    #[test]
    fn only_this_user_can_read_the_key() {
        use std::os::unix::fs::PermissionsExt;
        let folder = TempDir::new().unwrap();
        let database = in_use(folder.path());
        let key = key_file(&database);
        let mode = || fs::metadata(&key).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(), 0o600);
        // As a careless copy leaves it.
        fs::set_permissions(&key, fs::Permissions::from_mode(0o644)).unwrap();
        opened(&database).unwrap();
        assert_eq!(mode(), 0o600);
    }

    #[test]
    fn it_can_move_with_its_key_and_never_without() {
        let (folder, other) = (TempDir::new().unwrap(), TempDir::new().unwrap());
        let database = in_use(folder.path());
        let moved = other.path().join("hub.db");
        fs::copy(&database, &moved).unwrap();
        let error = opened(&moved).unwrap_err().to_string();
        assert!(error.contains("is missing") && error.contains("forget-secrets"), "{error}");
        assert!(!key_file(&moved).exists(), "a new key would hide that the old one is missing");
        fs::write(key_file(&moved), BASE64_STANDARD.encode([7; 32])).unwrap();
        assert!(opened(&moved).unwrap_err().to_string().contains("isn't the key"));
        fs::write(key_file(&moved), "broken").unwrap();
        assert!(opened(&moved).unwrap_err().to_string().contains("isn't a key"));
        fs::copy(key_file(&database), key_file(&moved)).unwrap();
        assert_eq!(asked(&opened(&moved).unwrap(), READ).unwrap(), "planted");
    }

    #[test]
    fn a_copy_from_before_there_was_a_key_gets_the_one_that_is_there() {
        let folder = TempDir::new().unwrap();
        let database = in_use(folder.path());
        let key = fs::read(key_file(&database)).unwrap();
        fs::remove_file(&database).unwrap();
        opened(&database).unwrap();
        opened(&database).unwrap();
        assert_eq!(fs::read(key_file(&database)).unwrap(), key);
    }

    #[test]
    fn it_begins_again_only_if_the_key_is_lost() {
        let folder = TempDir::new().unwrap();
        let database = in_use(folder.path());
        let key = key_file(&database);
        let begin = || Vault::begin_again(&Connection::open(&database).unwrap(), &database).map(|_| ());
        assert!(begin().unwrap_err().to_string().contains("nothing is lost"));
        fs::write(&key, BASE64_STANDARD.encode([7; 32])).unwrap();
        begin().unwrap();
        assert_eq!(
            fs::read_to_string(key.with_extension("key.old")).unwrap(),
            BASE64_STANDARD.encode([7; 32])
        );
        assert!(asked(&opened(&database).unwrap(), READ).is_err());
        fs::remove_file(&key).unwrap();
        begin().unwrap();
        opened(&database).unwrap();
        let empty = Connection::open(folder.path().join("other.db")).unwrap();
        let error = Vault::begin_again(&empty, &folder.path().join("other.db")).map(|_| ()).unwrap_err();
        assert!(error.to_string().contains("nothing is encrypted yet"));
    }
}
