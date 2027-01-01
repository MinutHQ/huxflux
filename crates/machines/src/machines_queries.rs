use huxflux_access::hash_token;
use huxflux_kernel::{Error, ErrorKind, MachineId, Result};
use huxflux_protocol::Isolation;
use rusqlite::Connection;

use crate::{machines_model::Machine, machines_store};

pub fn machines(connection: &Connection) -> Result<Vec<Machine>> {
    machines_store::machines(connection)
}

/// The machine a token belongs to.
pub fn authenticate(connection: &Connection, token: &str) -> Result<Machine> {
    machines_store::machine_with_token(connection, &hash_token(token))?.ok_or_else(|| {
        Error::new(ErrorKind::Unauthenticated, "unknown_machine", "This machine is not paired with the hub.")
    })
}

/// Whether the code of a machine that the hub made elsewhere is still unused, so its runner never came.
pub fn waits_for_runner(connection: &Connection, id: MachineId) -> Result<bool> {
    machines_store::has_own_code(connection, id)
}

/// What people call this harness. Its name if no machine knows it any more, such as after a plugin was removed.
pub fn harness_title(connection: &Connection, name: &str) -> Result<String> {
    let all = machines(connection)?.into_iter().flat_map(|machine| machine.harnesses);
    let known = all.into_iter().find(|harness| harness.name == name);
    Ok(known.map_or_else(|| name.to_owned(), |harness| harness.title))
}

/// The kinds of the commands that it hasn't finished, oldest first.
pub fn waiting_work(connection: &Connection, id: MachineId) -> Result<Vec<String>> {
    machines_store::waiting_kinds(connection, id)
}

/// Refuses early what the machine would refuse. One that hasn't said yet decides when the agent starts.
pub fn check_isolation(connection: &Connection, id: MachineId, wanted: Isolation) -> Result<()> {
    let ways =
        machines_store::machine_with_id(connection, id)?.map(|machine| machine.isolation).unwrap_or_default();
    if ways.is_empty() || wanted == Isolation::AsYou {
        return Ok(());
    }
    let refused = |why: &str| Err(Error::conflict("limits_unavailable", why.to_owned()));
    match ways.into_iter().find(|way| way.isolation == wanted) {
        None => refused("This machine doesn't offer this way to limit agents. Choose another one."),
        Some(way) => way.problem.map_or(Ok(()), |problem| refused(&problem)),
    }
}
