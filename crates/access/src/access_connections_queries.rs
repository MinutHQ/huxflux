use huxflux_kernel::{ConnectionId, Error, ErrorKind, Result, harmless_name};
use huxflux_protocol::BotAuthor;
use rusqlite::Connection;

use crate::{
    access_connections_model::{OutsideAgent, Rights},
    access_connections_store,
    access_secrets::hash_token,
};

/// Those that still have a key.
pub fn connections(connection: &Connection) -> Result<Vec<OutsideAgent>> {
    access_connections_store::connections(connection)
}

/// The outside agent that a key belongs to. A key of an app or an agent isn't one of these.
pub fn authenticate_connection(connection: &Connection, token: &str) -> Result<OutsideAgent> {
    access_connections_store::with_token(connection, &hash_token(token))?.ok_or_else(|| {
        let text = "This key is wrong or was taken back.";
        Error::new(ErrorKind::Unauthenticated, "unknown_connection", text)
    })
}

/// What it may do now. Read this in the transaction that does it, because the user can change it at any time.
pub fn rights(connection: &Connection, id: ConnectionId) -> Result<Rights> {
    let found = access_connections_store::find(connection, id)?;
    found.map(|one| one.rights).ok_or_else(|| {
        Error::denied(
            "connection_removed",
            "The user has taken back the access of the one who asked for this.",
        )
    })
}

/// How to call it. It keeps its name when it is removed.
pub fn connection_name(connection: &Connection, id: ConnectionId) -> Result<String> {
    let found = access_connections_store::even_removed(connection, id)?;
    Ok(found.map_or_else(|| "an outside agent".into(), |one| one.name))
}

/// How a message shows it, also after it was removed.
pub fn bot_author(connection: &Connection, id: ConnectionId) -> Result<BotAuthor> {
    let found = access_connections_store::even_removed(connection, id)?;
    let (name, picture) =
        found.map_or_else(|| ("an outside agent".into(), None), |one| (one.name, one.picture));
    Ok(BotAuthor { id, name: harmless_name(&name), picture })
}
