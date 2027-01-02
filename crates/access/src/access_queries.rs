use huxflux_kernel::{Error, ErrorKind, Result};
use rusqlite::Connection;

use crate::{access_model::Client, access_secrets::hash_token, access_store};

pub fn clients(connection: &Connection) -> Result<Vec<Client>> {
    access_store::clients(connection)
}

/// The client a token belongs to.
pub fn authenticate_client(connection: &Connection, token: &str) -> Result<Client> {
    access_store::client_with_token(connection, &hash_token(token))?.ok_or_else(|| {
        let text = "This token is wrong or was taken back. Pair again with a new code.";
        Error::new(ErrorKind::Unauthenticated, "unknown_client", text)
    })
}
