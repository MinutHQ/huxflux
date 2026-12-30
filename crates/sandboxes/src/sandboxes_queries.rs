use huxflux_kernel::{Error, MachineId, Result, SandboxId};
use huxflux_profiles::{credential_header, limits_of_sandbox, may_work_in};
use huxflux_protocol::Limits;
use huxflux_store::{NewEvent, Tx};
use rusqlite::Connection;

use crate::{sandboxes_kind::Blueprint, sandboxes_model::Sandbox, sandboxes_store};

pub fn sandboxes(connection: &Connection) -> Result<Vec<Sandbox>> {
    sandboxes_store::sandboxes(connection)
}

pub fn is_sandbox(connection: &Connection, machine: MachineId) -> Result<bool> {
    Ok(sandboxes_store::on_machine(connection, machine)?.is_some())
}

/// A sandbox has the same limits for all who work in it, so an agent that may reach less can't work there.
pub fn check_fits(connection: &Connection, machine: MachineId, agent: &Limits) -> Result<()> {
    let Some(sandbox) = sandboxes_store::on_machine(connection, machine)? else { return Ok(()) };
    if may_work_in(agent, &limits_of_sandbox(connection, sandbox.profile)?) {
        return Ok(());
    }
    Err(Error::conflict(
        "sandbox_reaches_more",
        "This sandbox can reach more than the agent may. Give the agent the same profile with the local sandbox, or \
         choose another sandbox.",
    ))
}

pub(crate) fn found(connection: &Connection, id: SandboxId) -> Result<Sandbox> {
    sandboxes_store::find(connection, id)?
        .ok_or_else(|| Error::not_found("sandbox_not_found", "There is no such sandbox."))
}

pub(crate) fn blueprint(connection: &Connection, sandbox: Sandbox) -> Result<Blueprint> {
    let limits = limits_of_sandbox(connection, sandbox.profile)?;
    let with_header =
        |used: &huxflux_protocol::UsedCredential| Ok((used.clone(), credential_header(connection, used.id)?));
    let credentials = limits.credentials.iter().map(with_header).collect::<Result<_>>()?;
    let Sandbox { id, name, image, .. } = sandbox;
    Ok(Blueprint { id, name, image, limits, credentials, token: None })
}

/// Saves it and tells everyone who follows.
pub(crate) fn save(tx: &mut Tx<'_>, kind: &'static str, actor: Option<String>, one: &Sandbox) -> Result<()> {
    sandboxes_store::save(tx.connection(), one)?;
    tx.publish(NewEvent { topic: "sandboxes".into(), kind, actor, data: serde_json::to_value(one)? })
}
