//! Brings unfinished work away from a machine that is about to be gone.

use std::time::Duration;

use huxflux_kernel::{Error, MachineId, Result, WorkspaceId};
use huxflux_machines::Live;
use huxflux_protocol::{Effort, SAVE_WORK, SaveWork, SavedWork};
use huxflux_store::Store;
use rusqlite::Connection;

use crate::{
    commands::keep_saved_work::keep_saved_work, workspaces_queries::workspaces_on, workspaces_saved_store,
};

/// For one workspace. It includes sending all of its files.
const PATIENCE: Duration = Duration::from_mins(10);
/// Agents can still be working, so each round saves what is new since the last.
const ROUNDS: usize = 3;
const NAMED: usize = 5;

#[derive(Clone)]
pub struct Rescue {
    pub store: Store,
    pub live: Live,
    /// The hub takes no larger file.
    pub max_bytes: u64,
}

/// What a look at all workspaces of a machine brought.
#[derive(Default)]
struct Round {
    has_work: bool,
    left_out: Vec<String>,
    failure: Option<Error>,
}

impl Rescue {
    /// Whether there is work that would be lost with the machine.
    pub async fn has_unsaved(&self, machine: MachineId) -> Result<bool> {
        let round = self.round(machine, Effort::Look).await?;
        match round.failure {
            Some(failure) => Err(failure),
            None => Ok(round.has_work || !round.left_out.is_empty()),
        }
    }

    /// Fails if `save` would, and changes nothing.
    pub async fn can_save(&self, machine: MachineId) -> Result<()> {
        self.round(machine, Effort::Try).await?.checked()
    }

    /// Saves as much as it can. Fails if anything would be lost with the machine.
    pub async fn save(&self, machine: MachineId) -> Result<()> {
        for _ in 0..ROUNDS {
            let round = self.round(machine, Effort::Save).await?;
            let has_work = round.has_work;
            round.checked()?;
            if !has_work {
                return Ok(());
            }
        }
        Err(Error::conflict("work_changes", "Its agents keep changing files. Stop them first."))
    }

    async fn round(&self, machine: MachineId, effort: Effort) -> Result<Round> {
        let mut round = Round::default();
        for (workspace, known) in self.store.read(move |connection| places(connection, machine)).await? {
            let wanted = SaveWork { workspace, known, max_bytes: self.max_bytes, effort };
            match self.live.ask::<SavedWork>(machine, SAVE_WORK, &wanted, PATIENCE).await {
                Ok(saved) => {
                    round.has_work |= !saved.pieces.is_empty();
                    round.left_out.extend(saved.left_out.iter().cloned());
                    if effort == Effort::Save {
                        self.store.write(move |tx| keep_saved_work(tx, workspace, saved)).await?;
                    }
                }
                // Nothing is left of it that could be saved.
                Err(error) if error.code() == "workspace_missing" => {}
                // The others may still work.
                Err(error) => round.failure = round.failure.or(Some(error)),
            }
        }
        Ok(round)
    }
}

impl Round {
    fn checked(self) -> Result<()> {
        if let Some(failure) = self.failure {
            return Err(failure);
        }
        if self.left_out.is_empty() {
            return Ok(());
        }
        let more = self.left_out.len().saturating_sub(NAMED);
        let mut names = self.left_out;
        names.truncate(NAMED);
        let more = if more > 0 { format!(" and {more} more") } else { String::new() };
        let text =
            format!("These are too large to save, or repositories of their own: {}{more}.", names.join(", "));
        Err(Error::conflict("work_left_out", text))
    }
}

/// With the names of the work that is safe already.
fn places(connection: &Connection, machine: MachineId) -> Result<Vec<(WorkspaceId, Vec<String>)>> {
    let known = |id| {
        let saved = workspaces_saved_store::saved(connection, id)?;
        Ok((id, saved.into_iter().flat_map(|copy| copy.pieces).collect()))
    };
    workspaces_on(connection, machine)?.into_iter().map(|one| known(one.id)).collect()
}
