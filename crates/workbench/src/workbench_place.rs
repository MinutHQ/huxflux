use std::{fmt::Display, str::FromStr, time::Duration};

use huxflux_agents::{agent_in, reach};
use huxflux_kernel::{Error, MachineId, Result, WorkspaceId};
use huxflux_machines::{Live, machines};
use huxflux_policy::Caller;
use huxflux_protocol::Limits;
use huxflux_sandboxes::wake_sandbox;
use huxflux_web::Web;
use huxflux_workspaces::{WorkspaceState, begin_workspace, workspace};
use serde::{Serialize, de::DeserializeOwned};

/// For what a machine answers at once. A large repository on a slow disk needs a while.
pub(crate) const PATIENCE: Duration = Duration::from_secs(30);

pub(crate) const SANDBOX_WAKING: &str = "sandbox_waking";

/// A workspace that can be used now.
pub struct Place {
    pub(crate) id: WorkspaceId,
    pub machine: MachineId,
    /// What its agent can reach. Nothing if it has no agent.
    pub(crate) limits: Limits,
    live: Live,
    /// Its place is gone, or was never made.
    is_planned: bool,
}

impl Place {
    pub async fn find(web: &Web, live: Live, caller: Caller, id: WorkspaceId) -> Result<Self> {
        caller.require_user()?;
        let read = web.store.read(move |connection| {
            let found = workspace(connection, id)?
                .ok_or_else(|| Error::not_found("workspace_not_found", "There is no such workspace."))?;
            let is_planned = found.state == WorkspaceState::Planned;
            if found.state != WorkspaceState::Ready && !is_planned {
                return Err(not_ready());
            }
            let agent = agent_in(connection, id)?;
            let limits = agent.map(|agent| reach(connection, agent)).transpose()?;
            Ok((found.machine, limits.unwrap_or_default(), is_planned))
        });
        let (machine, limits, is_planned) = read.await?;
        Ok(Self { id, machine, limits, live, is_planned })
    }

    /// The user does something there, so it isn't paused. If it was, it starts, and this fails until it is ready.
    pub async fn wake(&self, web: &Web) -> Result<()> {
        // First, because a pause that comes in between looks at this.
        self.note_use(web);
        if self.is_planned {
            let id = self.id;
            web.store.write(move |tx| begin_workspace(tx, id)).await?;
        }
        let id = self.machine;
        let known = web.store.read(machines).await?;
        if !known.iter().any(|machine| machine.id == id && machine.asleep) {
            return self.checked();
        }
        if web.store.write(move |tx| wake_sandbox(tx, Caller::User, id)).await? {
            let text = "The sandbox was paused and starts now. Try again in a moment.";
            return Err(Error::conflict(SANDBOX_WAKING, text));
        }
        self.checked()
    }

    fn checked(&self) -> Result<()> {
        if self.is_planned { Err(not_ready()) } else { Ok(()) }
    }

    /// Where to ask for longer than one answer.
    pub(crate) fn machine(self) -> Result<(Live, MachineId)> {
        self.checked()?;
        Ok((self.live, self.machine))
    }

    pub(crate) fn note_use(&self, web: &Web) {
        self.live.note_use(self.machine, web.store.clock.now().as_millisecond());
    }

    pub(crate) async fn ask<T: DeserializeOwned>(
        &self,
        kind: &'static str,
        content: &(impl Serialize + Sync),
        patience: Duration,
    ) -> Result<T> {
        self.checked()?;
        self.live.ask(self.machine, kind, content, patience).await
    }
}

fn not_ready() -> Error {
    Error::conflict("workspace_not_ready", "The workspace isn't ready to be used. Try again in a moment.")
}

pub(crate) fn id<T: FromStr<Err: Display>>(text: &str) -> Result<T> {
    text.parse().map_err(|error: T::Err| Error::invalid("invalid_id", error.to_string()))
}
