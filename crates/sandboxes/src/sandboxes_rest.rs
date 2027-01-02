//! When a sandbox ends or is paused, and what wakes it.

use std::sync::Arc;

use huxflux_kernel::Result;
use huxflux_machines::{machines, put_to_sleep, waiting_work};
use huxflux_protocol::{
    ASK, Ability, FOLLOW_CHANGES, REMOVE_WORKSPACE, RENAME_LINE, SET_HARNESSES, STOP_PROGRAMS, STOP_TURN,
};
use huxflux_store::{Store, Tx};
use rusqlite::Connection;

use crate::{
    sandboxes_events::SandboxEvent,
    sandboxes_kind::{SandboxKind, Surroundings},
    sandboxes_model::{MINUTE, Sandbox, Stage},
    sandboxes_queries::{sandboxes, save},
    sandboxes_store,
};

/// What a paused one does when something else wakes it. Nobody waits for it.
const CAN_WAIT: [&str; 7] =
    [ASK, FOLLOW_CHANGES, REMOVE_WORKSPACE, RENAME_LINE, SET_HARNESSES, STOP_PROGRAMS, STOP_TURN];

pub(crate) struct Rest {
    pub(crate) store: Store,
    pub(crate) kind: Arc<dyn SandboxKind>,
    pub(crate) around: Arc<dyn Surroundings>,
}

impl Rest {
    fn now(&self) -> i64 {
        self.store.clock.now().as_millisecond()
    }

    /// Ends those whose time is over, and warns before.
    pub(crate) async fn pass_time(&self) -> Result<()> {
        let (now, name) = (self.now(), self.kind.name().to_owned());
        let mine = move |connection: &Connection| {
            Ok(sandboxes(connection)?.into_iter().filter(|one| one.kind == name).collect::<Vec<_>>())
        };
        for one in self.store.read(mine).await? {
            let then = one.clone().at(now);
            if then == one {
                continue;
            }
            let is_over = then.stage == Stage::Over;
            let happened = if is_over { SandboxEvent::Ended } else { SandboxEvent::Ending };
            let changed = self.store.write(move |tx| {
                let current = sandboxes_store::find(tx.connection(), one.id)?;
                // The user may have given it more time since.
                if current.as_ref() == Some(&one) {
                    save(tx, happened, None, &then).map(|()| true)
                } else {
                    Ok(false)
                }
            });
            if changed.await? && !is_over {
                tracing::info!("the time of a sandbox is almost over");
            }
        }
        Ok(())
    }

    /// Whether nothing has happened in it for long enough. If that isn't known, it isn't due.
    pub(crate) async fn is_due(&self, one: &Sandbox) -> Result<bool> {
        if !self.kind.abilities().can_pause() {
            return Ok(false);
        }
        let (around, one, now) = (Arc::clone(&self.around), one.clone(), self.now());
        let machine = one.machine;
        let is_quiet = self.store.read(move |connection| is_quiet(connection, around.as_ref(), &one, now));
        if !is_quiet.await? {
            return Ok(false);
        }
        match self.around.still_runs(machine).await {
            Ok(still_runs) => Ok(!still_runs),
            Err(error) => {
                tracing::debug!("a sandbox isn't paused, because nobody knows what runs in it: {error}");
                Ok(false)
            }
        }
    }

    /// Returns false if something came up since it was found to be due.
    pub(crate) async fn pause(&self, one: &Sandbox) -> Result<bool> {
        let (around, id) = (Arc::clone(&self.around), one.id);
        let keeps = self.kind.abilities().can(Ability::KeptFiles);
        let write = move |tx: &mut Tx<'_>| {
            let now = tx.now().as_millisecond();
            let Some(one) = sandboxes_store::find(tx.connection(), id)? else { return Ok(false) };
            if !is_quiet(tx.connection(), around.as_ref(), &one, now)? {
                return Ok(false);
            }
            put_to_sleep(tx, one.machine)?;
            if !keeps {
                around.leave(tx, one.machine, now)?;
            }
            save(tx, SandboxEvent::Paused, None, &one.paused(now)).map(|()| true)
        };
        self.store.write(write).await
    }
}

fn is_quiet(connection: &Connection, around: &dyn Surroundings, one: &Sandbox, now: i64) -> Result<bool> {
    let Some(minutes) = one.pause_minutes.filter(|_| one.can_rest()) else { return Ok(false) };
    if !waiting_work(connection, one.machine)?.is_empty() {
        return Ok(false);
    }
    let since =
        around.quiet_since(connection, one.machine)?.map(|since| since.max(one.since_ms.unwrap_or(0)));
    Ok(since.is_some_and(|since| now - since >= i64::from(minutes) * MINUTE))
}

/// Wakes those that work waits for, whoever sent it, and notices those that are awake.
pub(crate) async fn look_at_sleepers(store: &Store) -> Result<()> {
    if store.read(changes).await?.is_empty() {
        return Ok(());
    }
    let write = |tx: &mut Tx<'_>| {
        for one in changes(tx.connection())? {
            let kind = if one.stage == Stage::Waking { SandboxEvent::Waking } else { SandboxEvent::Awake };
            save(tx, kind, None, &one)?;
        }
        Ok(())
    };
    store.write(write).await
}

fn changes(connection: &Connection) -> Result<Vec<Sandbox>> {
    let machines = machines(connection)?;
    let mut changed = Vec::new();
    for one in sandboxes(connection)? {
        let machine = machines.iter().find(|machine| machine.id == one.machine);
        if one.stage == Stage::Waking && machine.is_some_and(|machine| machine.connected && !machine.asleep) {
            changed.push(Sandbox { stage: Stage::Usual, ..one });
        } else if one.stage == Stage::Paused
            && waiting_work(connection, one.machine)?.iter().any(|kind| !CAN_WAIT.contains(&kind.as_str()))
        {
            changed.push(one.waking());
        }
    }
    Ok(changed)
}
