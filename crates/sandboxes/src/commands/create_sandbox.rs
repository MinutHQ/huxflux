use huxflux_kernel::{Result, SandboxId};
use huxflux_machines::add_machine;
use huxflux_policy::Caller;
use huxflux_profiles::{Access, limits_of_sandbox};
use huxflux_store::Tx;

use crate::{
    sandboxes_events::SandboxEvent,
    sandboxes_kind::Kinds,
    sandboxes_model::{NewSandbox, Sandbox, Stage},
    sandboxes_queries::save,
    sandboxes_saving::SavingChoice,
};

/// Saves what is wanted. The service then makes it.
pub fn create_sandbox(tx: &mut Tx<'_>, caller: Caller, kinds: &Kinds, new: NewSandbox) -> Result<SandboxId> {
    caller.require_user()?;
    let NewSandbox { name, kind, image, level, profile, minutes, pause_minutes } = new.checked()?;
    let known = kinds.find(&kind)?;
    let abilities = known.abilities();
    let runs_in = abilities.runs_in;
    let limits = limits_of_sandbox(
        tx.connection(),
        Access { runs_in, level, profile, browser: huxflux_protocol::Browser::None },
    )?;
    abilities.check(known.title(), &limits)?;
    let (minutes, pause_minutes) = (abilities.minutes(minutes)?, abilities.pause(pause_minutes)?);
    let (id, machine) = (SandboxId::generate(), add_machine(tx, caller, &name)?);
    let one = Sandbox {
        id,
        machine,
        name,
        kind,
        image,
        runs_in,
        level,
        profile,
        is_wanted: true,
        is_running: false,
        problem: None,
        minutes,
        pause_minutes,
        left_ms: None,
        since_ms: None,
        ends_at_ms: None,
        stage: Stage::Usual,
        is_saved: false,
        at_risk: None,
        saving: SavingChoice::default(),
    };
    save(tx, SandboxEvent::Created, Some(caller.name()), &one)?;
    Ok(id)
}
