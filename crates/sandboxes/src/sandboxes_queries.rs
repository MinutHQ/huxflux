use huxflux_kernel::{Error, MachineId, Result, SandboxId};
use huxflux_profiles::{Access, credential_header, given_on, limits_of_sandbox, may_work_in, with_given_on};
use huxflux_protocol::{Ability, Browser, Limits, RunsIn, UsedCredential};
use huxflux_store::{NewEvent, Tx};
use rusqlite::Connection;

use crate::{
    sandboxes_events::SandboxEvent,
    sandboxes_kind::{Blueprint, Kinds, SandboxKind},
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

/// Whether credentials can be added outside of this sandbox. `None` if this machine isn't one.
pub fn hides_credentials(connection: &Connection, kinds: &Kinds, machine: MachineId) -> Result<Option<bool>> {
    let Some(sandbox) = sandboxes_store::on_machine(connection, machine)? else { return Ok(None) };
    let kind = kinds.find(&sandbox.kind);
    Ok(Some(kind.is_ok_and(|kind| kind.abilities().can(Ability::HiddenCredentials))))
}

/// Whether this machine can use a credential for these hosts. If it is no sandbox, its own runner sees to that.
pub fn check_credential(
    connection: &Connection,
    kinds: &Kinds,
    machine: MachineId,
    used: &UsedCredential,
) -> Result<()> {
    let Some(sandbox) = sandboxes_store::on_machine(connection, machine)? else { return Ok(()) };
    let kind = kinds.find(&sandbox.kind)?;
    kind.abilities().check_given(kind.title(), used)
}

/// A sandbox has the same limits for all who work in it, so an agent that may reach less can't work there.
pub fn check_fits(connection: &Connection, machine: MachineId, agent: &Limits) -> Result<()> {
    let Some(sandbox) = sandboxes_store::on_machine(connection, machine)? else { return Ok(()) };
    // A sandbox is less than what it may have, so that is no mistake.
    if agent.is_unlimited() {
        return Ok(());
    }
    // Asked of this hub, because what runs in there could say anything.
    if agent.runs_in != sandbox.runs_in {
        let text = match sandbox.runs_in {
            RunsIn::CloudSandbox => "This machine is a sandbox at a cloud service. Choose that as the place.",
            _ => "This machine is a sandbox on your computer. Choose that as the place.",
        };
        return Err(Error::conflict("limits_unavailable", text));
    }
    if may_work_in(agent, &limits_of_sandbox(connection, access_of(&sandbox))?) {
        return Ok(());
    }
    Err(Error::conflict(
        "sandbox_reaches_more",
        "This sandbox can reach more than the agent may. Give the agent full access in its sandbox or the same profile, \
         or choose another sandbox.",
    ))
}

/// What an agent with these limits reaches on this machine. In a sandbox, that is what the sandbox can,
/// whatever the agent was given.
pub fn reach_on(connection: &Connection, machine: MachineId, own: Limits) -> Result<Limits> {
    let Some(sandbox) = sandboxes_store::on_machine(connection, machine)? else { return Ok(own) };
    let all = limits_of_sandbox(connection, access_of(&sandbox))?;
    let mut all = with_given_on(connection, machine, all)?;
    all.readable = own.readable;
    // What runs there is not on the computer of the user's Chrome.
    Ok(Limits { browser: own.browser.min(Browser::Own), ..all })
}

fn access_of(sandbox: &Sandbox) -> Access {
    let Sandbox { runs_in, level, profile, .. } = *sandbox;
    Access { runs_in, level, profile, browser: Browser::None }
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
    let mut limits = limits_of_sandbox(connection, access_of(&sandbox))?;
    // The profile can have changed since the sandbox was made.
    kind.abilities().check(kind.title(), &limits)?;
    for used in given_on(connection, sandbox.machine)? {
        // What this kind can't hold is left out. An error would stop the sandbox, and whoever gave it was told.
        let fits = kind.abilities().check_given(kind.title(), &used).is_ok();
        if fits && !limits.credentials.iter().any(|one| one.id == used.id) {
            limits.credentials.push(used);
        }
    }
    let with_header = |used: &UsedCredential| Ok((used.clone(), credential_header(connection, used.id)?));
    let credentials = limits.credentials.iter().map(with_header).collect::<Result<_>>()?;
    let Sandbox { id, name, image, ends_at_ms, .. } = sandbox;
    Ok(Blueprint { id, name, image, limits, credentials, token: None, home: None, ends_at_ms })
}

/// Saves it and tells everyone who follows.
pub(crate) fn save(
    tx: &mut Tx<'_>,
    happened: fn(Sandbox) -> SandboxEvent,
    actor: Option<String>,
    one: &Sandbox,
) -> Result<()> {
    sandboxes_store::save(tx.connection(), one)?;
    tx.publish(NewEvent::new(crate::TOPIC, actor, &happened(one.clone()))?)
}
