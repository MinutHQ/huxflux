use huxflux_kernel::{Error, ErrorKind, Result};
use rusqlite::Connection;

use crate::{machines_model::Machine, machines_secrets, machines_store};

pub fn machines(connection: &Connection) -> Result<Vec<Machine>> {
    machines_store::machines(connection)
}

/// The machine a token belongs to.
pub fn authenticate(connection: &Connection, token: &str) -> Result<Machine> {
    machines_store::machine_with_token(connection, &machines_secrets::hash_token(token))?.ok_or_else(|| {
        Error::new(ErrorKind::Unauthenticated, "unknown_machine", "This machine is not paired with the hub.")
    })
}
