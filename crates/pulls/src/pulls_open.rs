//! Opens a pull request for the user. Asked right away, next to the queue, because somebody waits for it.

use std::sync::Arc;

use huxflux_agents::agent_in;
use huxflux_kernel::{AgentId, Error, PullId, Result, WorkspaceId};
use huxflux_policy::Caller;
use huxflux_store::Store;
use huxflux_workspaces::{Publication, work_in, workspace};
use rusqlite::Connection;

use crate::{
    commands::add_opened::add_opened,
    pulls_ask::ask,
    pulls_code_hosts::{CodeHosts, PullAddress},
    pulls_host::{CodeHost, FoundRepository, NewPull, Request},
};

const LONGEST_TITLE: usize = 1000;
const LONGEST_TEXT: usize = 60_000;

/// What the user wants to open.
#[derive(Clone, Debug, serde::Deserialize, utoipa::ToSchema)]
pub struct OpenPull {
    /// Its work must have been pushed.
    pub workspace: WorkspaceId,
    pub title: String,
    #[serde(default)]
    pub text: String,
    /// The line to merge into. Without it, the main one of the repository.
    pub base: Option<String>,
    #[serde(default)]
    pub draft: bool,
}

/// Where the work of a workspace is.
struct Pushed {
    agent: AgentId,
    host: Arc<dyn CodeHost>,
    repository: String,
    line: String,
}

/// For a fork, it is opened in the repository that the fork was made from. If there is one already, returns that one.
pub async fn open_pull(store: &Store, hosts: &CodeHosts, caller: Caller, new: OpenPull) -> Result<PullId> {
    caller.require_user()?;
    let title = new.title.trim().to_owned();
    if title.is_empty() || title.len() > LONGEST_TITLE || new.text.len() > LONGEST_TEXT {
        return Err(Error::invalid("invalid_pull", "It needs a title, and a text of at most 60 KB."));
    }
    let (known, id) = (hosts.clone(), new.workspace);
    let Pushed { agent, host, repository, line } =
        store.read(move |connection| pushed(connection, &known, id)).await?;
    let of = ask(store, &host, Request::Repository, host.repository(&repository)).await?;
    let from = of.name.clone();
    let FoundRepository { name: into, main_line, .. } = match of.parent {
        Some(parent) => ask(store, &host, Request::Repository, host.repository(&parent)).await?,
        None => of,
    };
    let base = new.base.unwrap_or(main_line);
    if from == into && line == base {
        let text = format!("The work is on {line} itself, so there is nothing to merge it into.");
        return Err(Error::conflict("same_line", text));
    }
    let wanted = NewPull { from, line, base, title, text: new.text, draft: new.draft };
    let summary = ask(store, &host, Request::Open, host.open(&into, &wanted)).await?;
    let address = PullAddress { host: host.describe().id, repository: into, number: summary.number };
    store.write(move |tx| add_opened(tx, caller, agent, address, &summary)).await
}

fn pushed(connection: &Connection, hosts: &CodeHosts, id: WorkspaceId) -> Result<Pushed> {
    let workspace = workspace(connection, id)?
        .ok_or_else(|| Error::not_found("workspace_not_found", "There is no such workspace."))?;
    let agent = agent_in(connection, id)?
        .ok_or_else(|| Error::conflict("no_agent", "This workspace has no agent."))?;
    let mut published = work_in(connection, id)?.published;
    published.retain(|one| one.line.is_some() && one.line == workspace.line);
    let newest = published.into_iter().max_by_key(|one| one.last_at_ms);
    let Some(Publication { address, line: Some(line), .. }) = newest else {
        return Err(Error::conflict("not_pushed", "Push the work first."));
    };
    let Some((host, repository)) = hosts.recognise(&address) else {
        let text = format!("Huxflux knows no code host for {address}.");
        return Err(Error::conflict("unknown_code_host", text));
    };
    let host = hosts.all().into_iter().find(|one| one.describe().id == host);
    let host = host.ok_or_else(|| Error::conflict("unknown_code_host", "This code host is gone."))?;
    Ok(Pushed { agent, host, repository, line })
}
