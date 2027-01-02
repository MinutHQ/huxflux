//! Work in a sandbox that would be lost with it.

use std::sync::Arc;

use huxflux_kernel::{Error, Result, SandboxId};
use huxflux_store::Store;

use crate::{
    commands::remove_sandbox::let_go,
    sandboxes_events::SandboxEvent,
    sandboxes_kind::{FILES_LOST, Surroundings},
    sandboxes_model::{Sandbox, Stage},
    sandboxes_queries::save,
    sandboxes_saving::{Saving, saving},
    sandboxes_store,
};

pub(crate) struct Work {
    pub(crate) store: Store,
    pub(crate) around: Arc<dyn Surroundings>,
}

impl Work {
    /// The user deleted it, and wants its work saved. Returns whether it may go now.
    pub(crate) async fn leave(&self, one: &Sandbox, is_running: bool) -> Result<bool> {
        let saved =
            if one.is_saved && !is_running { Ok(()) } else { self.around.save_work(one.machine).await };
        let (id, why) = (one.id, saved.err().map(|error| kept(&error, is_running)));
        let decide = move |tx: &mut huxflux_store::Tx<'_>| {
            // The user can have started it again, or discarded its work.
            let current = sandboxes_store::find(tx.connection(), id)?;
            let Some(one) = current.filter(|one| one.stage == Stage::Leaving) else { return Ok(false) };
            if why.is_none() {
                return let_go(tx, one).map(|()| true);
            }
            let stage = if one.is_wanted { Stage::Usual } else { Stage::Over };
            save(tx, SandboxEvent::Checked, None, &Sandbox { stage, at_risk: why, ..one }).map(|()| false)
        };
        self.store.write(decide).await
    }

    /// Finds out early whether its work can be saved at the end. Returns whether all is well.
    pub(crate) async fn check(&self, one: &Sandbox) -> Result<bool> {
        if !self.saves(one).await? {
            return Ok(true);
        }
        let failed = self.around.can_save(one.machine).await.err();
        let is_well = failed.is_none();
        let at_risk = failed.map(|error| format!("Its work can't be saved then. {}", error.message()));
        self.note(one.id, move |one| Sandbox { at_risk, ..one }).await?;
        Ok(is_well)
    }

    /// Whether its work is saved if its files are lost.
    pub(crate) async fn saves(&self, one: &Sandbox) -> Result<bool> {
        Ok(self.saving(one).await?.on_loss)
    }

    async fn saving(&self, one: &Sandbox) -> Result<Saving> {
        let choice = one.saving;
        self.store.read(move |connection| Ok(saving(connection)?.unless(choice))).await
    }

    /// Right before it stops, with files that stay. Later, nobody can look at them. A service elsewhere says only
    /// afterwards whether it has kept them, so until then the hub has a copy of the work.
    pub(crate) async fn look(&self, one: &Sandbox, is_away: bool) -> Result<()> {
        let is_saved = matches!(self.around.has_unsaved(one.machine).await, Ok(false));
        self.note(one.id, move |one| Sandbox { is_saved, ..one }).await?;
        if is_away
            && self.saves(one).await?
            && let Err(error) = self.around.copy_work(one.machine).await
        {
            tracing::warn!("the work in a sandbox is only with its service while it stops: {error}");
        }
        Ok(())
    }

    /// Before it ends with its files, unless the user doesn't want that.
    pub(crate) async fn save(&self, one: &Sandbox) -> Result<()> {
        if !self.saves(one).await? {
            return self.look(one, false).await;
        }
        self.around.save_work(one.machine).await?;
        self.note(one.id, |one| Sandbox { is_saved: true, at_risk: None, ..one }).await
    }

    /// Its time is over, or it may not run any more.
    pub(crate) async fn lose(&self, one: &Sandbox, why: &Error) -> Result<()> {
        let text = format!("It had to stop, and not all of its work could be saved. {}", why.message());
        self.note(one.id, |one| Sandbox { at_risk: Some(text), ..one }).await
    }

    /// The kind did what it should, but could not keep the files. Whoever began since then has only what is there now.
    pub(crate) async fn unless_lost(&self, one: &Sandbox, done: Result<()>, since_ms: i64) -> Result<()> {
        let Err(error) = done else { return self.around.settle_copies(one.machine, false).await };
        if error.code() != FILES_LOST {
            return Err(error);
        }
        self.around.settle_copies(one.machine, true).await?;
        let (around, machine) = (Arc::clone(&self.around), one.machine);
        self.store.write(move |tx| around.leave(tx, machine, since_ms)).await?;
        let why = error.message();
        let text = format!(
            "The files since its last stop are lost. {why} Its agents go on with the work that could be saved before."
        );
        self.note(one.id, |one| Sandbox { at_risk: Some(text), ..one }).await
    }

    async fn note(
        &self,
        id: SandboxId,
        change: impl FnOnce(Sandbox) -> Sandbox + Send + 'static,
    ) -> Result<()> {
        let write = move |tx: &mut huxflux_store::Tx<'_>| {
            let Some(one) = sandboxes_store::find(tx.connection(), id)? else { return Ok(()) };
            let changed = change(one.clone());
            if changed == one { Ok(()) } else { save(tx, SandboxEvent::Checked, None, &changed) }
        };
        self.store.write(write).await
    }
}

fn kept(error: &Error, is_running: bool) -> String {
    if is_running {
        let why = error.message();
        return format!(
            "It was not deleted, because its work can't be saved. {why} Save it, or delete it with its work."
        );
    }
    "It was not deleted, because it is stopped and can have work that is nowhere else. Start it and delete it again, so \
     that its work is saved first, or delete it with its work."
        .into()
}
