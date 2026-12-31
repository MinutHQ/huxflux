//! When work is published, its code host is asked about it.

use huxflux_kernel::{MachineId, Result, WorkspaceId};
use huxflux_machines::Listener;
use huxflux_protocol::{RunnerEvent, WORKSPACE_PUBLISHED, WorkspacePublished};
use huxflux_store::{Store, Tx};
use huxflux_workspaces::{work_in, workspaces};

use crate::{
    pulls_code_hosts::CodeHosts,
    pulls_store::{self, Place},
};

/// Hears what machines say after `L` did, in the same transaction.
pub struct PullsListener<L> {
    pub first: L,
    pub hosts: CodeHosts,
}

impl<L: Listener> Listener for PullsListener<L> {
    fn received(&self, tx: &mut Tx<'_>, machine: MachineId, event: &RunnerEvent) -> Result<()> {
        self.first.received(tx, machine, event)?;
        if event.kind == WORKSPACE_PUBLISHED {
            let WorkspacePublished { workspace, .. } = event.content()?;
            follow(tx, &self.hosts, workspace)?;
        }
        Ok(())
    }
}

/// Also what was published before the hub knew its code host.
pub(crate) async fn follow_all(store: &Store, hosts: CodeHosts) -> Result<()> {
    let all = store.read(workspaces).await?;
    let follow_each =
        move |tx: &mut Tx<'_>| all.iter().try_for_each(|workspace| follow(tx, &hosts, workspace.id));
    store.write(follow_each).await
}

fn follow(tx: &mut Tx<'_>, hosts: &CodeHosts, workspace: WorkspaceId) -> Result<()> {
    let now_ms = tx.now().as_millisecond();
    for one in work_in(tx.connection(), workspace)?.published {
        let Some((host, name)) = hosts.recognise(&one.address) else { continue };
        let is_new = pulls_store::add_source(tx.connection(), &host, &name, workspace, &one.address)?;
        if !is_new && one.last_at_ms < now_ms {
            continue;
        }
        let place = pulls_store::place(tx.connection(), &host, &name)?.unwrap_or_default();
        ask_soon(tx, &host, &place.current.unwrap_or(name))?;
        if let Some(parent) = place.parent {
            ask_soon(tx, &host, &parent)?;
        }
    }
    Ok(())
}

/// Without the cursor, because the pull request may be older than the news that it is the worker's.
pub(crate) fn ask_soon(tx: &Tx<'_>, host: &str, name: &str) -> Result<()> {
    let known = pulls_store::place(tx.connection(), host, name)?.unwrap_or_default();
    let place = Place {
        name: name.into(),
        cursor: None,
        revision: known.revision + 1,
        next_at_ms: Some(tx.now().as_millisecond()),
        wait_until_ms: 0,
        failures: 0,
        problem: None,
        ..known
    };
    pulls_store::save_place(tx.connection(), host, &place)
}
