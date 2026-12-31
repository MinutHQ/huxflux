use huxflux_kernel::{Error, MachineId, Result, SandboxId};
use huxflux_profiles::{credential_header, limits_of_sandbox, may_work_in};
use huxflux_protocol::Limits;
use huxflux_store::{NewEvent, Tx};
use rusqlite::Connection;

use crate::{
    sandboxes_kind::{Blueprint, SandboxKind},
    sandboxes_model::{Sandbox, Stage, Unknown},
    sandboxes_store, sandboxes_unknown_store,
};

pub fn sandboxes(connection: &Connection) -> Result<Vec<Sandbox>> {
    sandboxes_store::sandboxes(connection)
}

/// The machines whose runner may come to the hub, until they have stopped or the user deletes them.
pub fn admitted_machines(connection: &Connection) -> Result<Vec<MachineId>> {
    let may_come = |one: &Sandbox| one.stage != Stage::Removed && (one.is_wanted || one.is_running);
    let all = sandboxes_store::sandboxes(connection)?;
    Ok(all.into_iter().filter(may_come).map(|one| one.machine).collect())
}

/// Those that are there, but that this hub knows nothing about.
pub fn unknown_sandboxes(connection: &Connection) -> Result<Vec<Unknown>> {
    let all = sandboxes_unknown_store::all(connection)?;
    Ok(all.into_iter().filter(|one| one.is_there).collect())
}

pub fn is_sandbox(connection: &Connection, machine: MachineId) -> Result<bool> {
    Ok(sandboxes_store::on_machine(connection, machine)?.is_some())
}

/// A sandbox has the same limits for all who work in it, so an agent that may reach less can't work there.
pub fn check_fits(connection: &Connection, machine: MachineId, agent: &Limits) -> Result<()> {
    let Some(sandbox) = sandboxes_store::on_machine(connection, machine)? else { return Ok(()) };
    // Its machine has said already which kind of sandbox it is.
    if may_work_in(agent, &limits_of_sandbox(connection, sandbox.profile, agent.isolation)?) {
        return Ok(());
    }
    Err(Error::conflict(
        "sandbox_reaches_more",
        "This sandbox can reach more than the agent may. Give the agent the same profile with a sandbox as its limit, or \
         choose another sandbox.",
    ))
}

pub(crate) fn found(connection: &Connection, id: SandboxId) -> Result<Sandbox> {
    sandboxes_store::find(connection, id)?
        .filter(|one| one.stage != Stage::Removed)
        .ok_or_else(|| Error::not_found("sandbox_not_found", "There is no such sandbox."))
}

pub(crate) fn blueprint(
    connection: &Connection,
    kind: &dyn SandboxKind,
    sandbox: Sandbox,
) -> Result<Blueprint> {
    let limits = limits_of_sandbox(connection, sandbox.profile, kind.abilities().isolation)?;
    // The profile can have changed since the sandbox was made.
    kind.abilities().check(kind.title(), &limits)?;
    let with_header =
        |used: &huxflux_protocol::UsedCredential| Ok((used.clone(), credential_header(connection, used.id)?));
    let credentials = limits.credentials.iter().map(with_header).collect::<Result<_>>()?;
    let Sandbox { id, name, image, ends_at_ms, .. } = sandbox;
    Ok(Blueprint { id, name, image, limits, credentials, token: None, home: None, ends_at_ms })
}

/// Saves it and tells everyone who follows.
pub(crate) fn save(tx: &mut Tx<'_>, kind: &'static str, actor: Option<String>, one: &Sandbox) -> Result<()> {
    sandboxes_store::save(tx.connection(), one)?;
    tx.publish(NewEvent { topic: crate::TOPIC.into(), kind, actor, data: serde_json::to_value(one)? })
}
