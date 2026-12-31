//! What a kind lists although no sandbox here belongs to it. The hub may be an old copy that doesn't know its newer work,
//! so only the user decides about it.

use huxflux_kernel::{Result, SandboxId};
use huxflux_store::{NewEvent, Store, Tx};

use crate::{
    sandboxes_kind::{Found, SandboxKind},
    sandboxes_model::{Fate, Unknown},
    sandboxes_unknown_store,
};

pub(crate) const UNKNOWN: &str = "sandbox.unknown";

pub(crate) fn save_unknown(tx: &mut Tx<'_>, kind: &'static str, one: &Unknown) -> Result<()> {
    sandboxes_unknown_store::save(tx.connection(), one)?;
    let data = serde_json::to_value(one)?;
    tx.publish(NewEvent { topic: crate::TOPIC.into(), kind, actor: None, data })
}

/// Notes those in `found`, and deletes what the user deleted before. A service can list that for a while.
pub(crate) async fn settle_unknown(store: &Store, kind: &dyn SandboxKind, found: Vec<Found>) -> Result<()> {
    let name = kind.name().to_owned();
    let to_delete = store.write(move |tx| note(tx, &name, &found)).await?;
    for one in to_delete {
        let removed = kind.remove(one.id).await;
        let problem = removed.as_ref().err().map(|error| format!("Deleting it failed. {}", error.message()));
        let now = Unknown { problem, is_there: removed.is_err(), ..one.clone() };
        if now != one {
            store.write(move |tx| save_unknown(tx, UNKNOWN, &now)).await?;
        }
    }
    Ok(())
}

fn note(tx: &mut Tx<'_>, kind: &str, found: &[Found]) -> Result<Vec<Unknown>> {
    let before = sandboxes_unknown_store::all(tx.connection())?;
    for one in before.iter().filter(|one| one.kind == kind && one.is_there) {
        if !found.iter().any(|found| found.id == one.id) {
            save_unknown(
                tx,
                UNKNOWN,
                &Unknown { is_there: false, is_running: false, problem: None, ..one.clone() },
            )?;
        }
    }
    let mut to_delete = Vec::new();
    for Found { id, is_running, since_ms } in found.iter().copied() {
        let known = before.iter().find(|one| one.id == id);
        if let Some(known) = known.filter(|one| one.fate == Fate::Deleted) {
            to_delete.push(known.clone());
            continue;
        }
        let fate = known.map_or(Fate::Undecided, |one| one.fate);
        let now =
            Unknown { id, kind: kind.into(), fate, is_there: true, is_running, since_ms, problem: None };
        if known != Some(&now) {
            save_unknown(tx, UNKNOWN, &now)?;
        }
    }
    Ok(to_delete)
}

/// So that it is known to be this hub's own, and unused, if the service still lists it.
pub(crate) fn remember_deleted(tx: &mut Tx<'_>, id: SandboxId, kind: String) -> Result<()> {
    let one = Unknown {
        id,
        kind,
        fate: Fate::Deleted,
        is_there: false,
        is_running: false,
        since_ms: None,
        problem: None,
    };
    sandboxes_unknown_store::save(tx.connection(), &one)
}
