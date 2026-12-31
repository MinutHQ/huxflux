use huxflux_kernel::{ArtifactKeyId, Error, ErrorKind, Result};
use huxflux_store::Store;
use rusqlite::Connection;

use crate::{
    access_artifact_keys_model::ArtifactKey, access_artifact_keys_store as store, access_secrets::hash_token,
};

pub(crate) const KIND: &str = "artifacts";

fn unknown() -> Error {
    let text = "This key is wrong or was taken back.";
    Error::new(ErrorKind::Unauthenticated, "unknown_artifact_key", text)
}

pub fn artifact_keys(connection: &Connection) -> Result<Vec<ArtifactKey>> {
    store::keys(connection)
}

/// Whether it looks like one, also if it was taken back.
pub fn is_artifact_key(token: &str) -> bool {
    let kind = token.strip_prefix("huxflux_").and_then(|rest| rest.split_once('_'));
    kind.is_some_and(|(kind, _)| kind == KIND)
}

/// What it may do now. Read this in the transaction that does it, because the user can change it at any time.
pub fn artifact_key(connection: &Connection, id: ArtifactKeyId) -> Result<ArtifactKey> {
    store::find(connection, id)?.ok_or_else(unknown)
}

/// The key that a token belongs to, never an app's or an outside agent's. Notes that it was used.
pub async fn use_artifact_key(db: &Store, token: &str) -> Result<ArtifactKey> {
    let hash = hash_token(token);
    let key = db.read(move |connection| store::with_token(connection, &hash)).await?.ok_or_else(unknown)?;
    let (id, now_ms) = (key.id, db.clock.now().as_millisecond());
    if key.is_use_new(now_ms) {
        db.write(move |tx| store::used(tx.connection(), id, now_ms)).await?;
    }
    Ok(key)
}
