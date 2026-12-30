//! Opens a pull request for the user. Asked right away, next to the queue, because somebody waits for it.

use std::{sync::Arc, time::Duration};

use huxflux_agents::agent_in;
use huxflux_kernel::{AgentId, Error, ErrorKind, PullId, Result, WorkspaceId};
use huxflux_policy::Caller;
use huxflux_store::{Store, Tx};
use huxflux_workspaces::{Publication, work_in, workspace};
use rusqlite::Connection;
use tokio::time::timeout;

use crate::{
    commands::add_opened::add_opened,
    pulls_host::{Answer, CodeHost, FoundRepository, HostError, HostErrorKind, NewPull, Request},
    pulls_model::{CodeHosts, PullAddress},
    pulls_queue::save_limit,
    pulls_store,
};

const LONGEST_REQUEST: Duration = Duration::from_mins(1);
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
    let host = hosts.0.iter().find(|one| one.describe().id == host).map(Arc::clone);
    let host = host.ok_or_else(|| Error::conflict("unknown_code_host", "This code host is gone."))?;
    Ok(Pushed { agent, host, repository, line })
}

/// A host that asked to wait is left alone, and what this costs counts.
async fn ask<T>(
    store: &Store,
    host: &Arc<dyn CodeHost>,
    request: Request,
    answer: impl Future<Output = Answer<T>>,
) -> Result<T> {
    let id = host.describe().id;
    let (name, now_ms) = (id.clone(), store.clock.now().as_millisecond());
    let account = store.read(move |connection| pulls_store::account(connection, &name)).await?;
    if let Some(problem) = account.problem.filter(|one| one.code == "rate_limited")
        && account.wait_until_ms > now_ms
    {
        return Err(Error::conflict("rate_limited", problem.message));
    }
    let answer = timeout(LONGEST_REQUEST, answer).await.map_err(|_| {
        Error::conflict("unavailable", "The code host took too long. Look there before you try again.")
    })?;
    if let Some(used) = answer.used {
        let limit = host.limit_of(request);
        store.write(move |tx: &mut Tx<'_>| save_limit(tx, &id, limit, used, false)).await?;
    }
    answer.result.map_err(refused)
}

fn refused(HostError { kind, message }: HostError) -> Error {
    let of = match kind {
        HostErrorKind::NotFound => ErrorKind::NotFound,
        HostErrorKind::NotAllowed => ErrorKind::Denied,
        _ => ErrorKind::Conflict,
    };
    Error::new(of, kind.code(), message)
}
