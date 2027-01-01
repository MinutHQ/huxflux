use huxflux_kernel::Result;
use huxflux_machines::machines;
use huxflux_protocol::MachineUpdate;
use huxflux_releases::{Outcome, Release, target};
use rusqlite::Connection;

use crate::{
    updates_going::{NO_SOURCE, Updates},
    updates_model::{Available, LastUpdate, MachineVersion, UpdateState, Wanted},
    updates_store::{choices, found, wanted},
};

/// `outcome` is what the process around the hub wrote down about the last change.
pub fn state(connection: &Connection, updates: &Updates, outcome: Option<Outcome>) -> Result<UpdateState> {
    let (choices, found) = (choices(connection)?, found(connection)?);
    let found = found.filter(|found| found.channel == choices.channel(updates.version()));
    let now = updates.now().clone();
    let newest = found.as_ref().and_then(|found| found.release.as_ref());
    let newest = newest.filter(|newest| newest.version > *updates.version());
    let machines = machines(connection)?.into_iter().filter_map(|machine| {
        let MachineUpdate { step, problem } = now.machines.get(&machine.id).cloned().unwrap_or_default();
        Some(MachineVersion { machine: machine.id, version: machine.version?, step, problem })
    });
    // Machines still need to know it after the hub has changed.
    let follows = now.machines.values().any(|machine| machine.step.is_some());
    let is_done = |wanted: &Wanted| wanted.version <= *updates.version() && !follows;
    Ok(UpdateState {
        version: updates.version().to_string(),
        cannot: updates.cannot().map(ToOwned::to_owned),
        cannot_look: updates.0.ways.source.is_none().then(|| NO_SOURCE.to_owned()),
        channel: choices.channel(updates.version()),
        automatic: choices.automatic(updates.version()),
        checked_at_ms: found.as_ref().map(|found| found.at_ms),
        // It was checked when it was found.
        available: newest
            .map(|newest| serde_json::from_str(&newest.signed.content))
            .transpose()?
            .map(available),
        wanted: wanted(connection)?.filter(|wanted| !is_done(wanted)).map(|wanted| wanted.when),
        step: now.step,
        problem: now.problem,
        last: outcome.map(|Outcome { attempt, at, problem }| LastUpdate {
            from: attempt.from.to_string(),
            to: attempt.to.to_string(),
            at_ms: at.as_millisecond(),
            problem,
        }),
        machines: machines.collect(),
    })
}

fn available(release: Release) -> Available {
    Available {
        version: release.version.to_string(),
        released_at_ms: release.released_at.as_millisecond(),
        size: release.programs.get(&target()).map(|program| program.size),
        notes: release.notes,
    }
}
