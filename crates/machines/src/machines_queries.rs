use huxflux_access::hash_token;
use huxflux_kernel::{Error, ErrorKind, MachineId, Result};
use huxflux_protocol::{AccessLevel, AccessWay, RunsIn};
use rusqlite::Connection;

use crate::{machines_model::Machine, machines_store};

pub fn machines(connection: &Connection) -> Result<Vec<Machine>> {
    let mut all = machines_store::machines(connection)?;
    if machines_store::is_browser_warning_seen(connection)? {
        for machine in &mut all {
            without_browser_warning(&mut machine.access);
        }
    }
    Ok(all)
}

pub(crate) fn without_browser_warning(ways: &mut [AccessWay]) {
    for way in ways {
        way.browser_warning = None;
    }
}

pub fn machine_name(connection: &Connection, id: MachineId) -> Result<Option<String>> {
    machines_store::name(connection, id)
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
pub fn check_access(
    connection: &Connection,
    id: MachineId,
    runs_in: RunsIn,
    level: AccessLevel,
) -> Result<()> {
    let ways = machines_store::machine_with_id(connection, id)?.map(|machine| machine.access);
    let ways = ways.unwrap_or_default();
    // Full access to a machine also counts in a sandbox, where it is less.
    if ways.is_empty() || (runs_in, level) == (RunsIn::Machine, AccessLevel::Full) {
        return Ok(());
    }
    let refused = |why: &str| Err(Error::conflict("limits_unavailable", why.to_owned()));
    match ways.into_iter().find(|way| (way.runs_in, way.level) == (runs_in, level)) {
        Some(way) => way.problem.map_or(Ok(()), |problem| refused(&problem)),
        None => refused(match runs_in {
            RunsIn::Machine => {
                "This machine is a sandbox. Choose the sandbox as the place where the agent runs."
            }
            RunsIn::LocalSandbox => "This machine isn't a sandbox on your computer. Choose one that is.",
            RunsIn::CloudSandbox => "This machine isn't a sandbox at a cloud service. Choose one that is.",
        }),
    }
}
