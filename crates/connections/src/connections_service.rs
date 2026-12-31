use std::collections::BTreeSet;

use huxflux_access::{CONNECTION_CHANGED, connections, rights};
use huxflux_agents::{agent, go_on_for};
use huxflux_kernel::{AgentId, ConnectionId, Error, ErrorKind, PullId, Result, Service};
use huxflux_policy::Caller;
use huxflux_protocol::Event;
use huxflux_pulls::pull;
use huxflux_store::{NewEvent, Replay, Store, Tx, current_seq, events_after};
use serde_json::json;
use tokio::sync::broadcast::{
    Receiver,
    error::{RecvError, TryRecvError},
};
use tokio_util::sync::CancellationToken;

use crate::{
    commands::{refresh::refresh, stop_request::stop},
    connections_callbacks_store, connections_store,
};

/// Events read from the database at once.
const PAGE: u32 = 500;
const PULL_LINKED: &str = "pull.linked";

/// Follows what happens, and brings the requests of outside agents up to date.
pub struct ConnectionsService {
    pub store: Store,
}

#[async_trait::async_trait]
impl Service for ConnectionsService {
    fn name(&self) -> &'static str {
        "connections"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        // Before reading, so that nothing falls in between.
        let mut live = self.store.subscribe();
        self.catch_up().await?;
        loop {
            let heard = tokio::select! {
                () = stop.cancelled() => return Ok(()),
                heard = live.recv() => heard,
            };
            let mut news = match heard {
                Err(RecvError::Closed) => return Ok(()),
                Ok(event) => News::of(&event),
                Err(RecvError::Lagged(_)) => News::Always,
            };
            // One look is enough for everything that is already here.
            news = news.max(drain(&mut live));
            let counts = match news {
                News::Never => false,
                News::WithWork => self.has_work().await?,
                News::Always => true,
            };
            if counts {
                self.catch_up().await?;
            }
        }
    }
}

/// When something that happened matters here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum News {
    /// What agents say comes often and changes no request. Neither does the news about requests.
    Never,
    /// As long as a request is open.
    WithWork,
    Always,
}

impl News {
    fn of(event: &Event) -> Self {
        if event.kind.starts_with("connection.") || event.kind == PULL_LINKED {
            Self::Always
        } else if event.kind.starts_with("entry.") || event.topic.starts_with("connection:") {
            Self::Never
        } else {
            Self::WithWork
        }
    }
}

fn drain(live: &mut Receiver<std::sync::Arc<Event>>) -> News {
    let mut news = News::Never;
    loop {
        news = news.max(match live.try_recv() {
            Ok(event) => News::of(&event),
            Err(TryRecvError::Lagged(_)) => News::Always,
            Err(TryRecvError::Empty | TryRecvError::Closed) => return news,
        });
    }
}

fn failed(error: &Error) -> anyhow::Error {
    anyhow::anyhow!("{error}")
}

impl ConnectionsService {
    async fn has_work(&self) -> anyhow::Result<bool> {
        let open = self.store.read(|connection| Ok(!connections_store::open(connection, None)?.is_empty()));
        open.await.map_err(|error| failed(&error))
    }

    /// In steps, because everyone else waits as long as one of them writes.
    async fn catch_up(&self) -> anyhow::Result<()> {
        while !self.store.write(step).await.map_err(|error| failed(&error))? {}
        Ok(())
    }
}

/// Everything since the last time, and what follows from it, in one transaction. Returns whether that was all.
fn step(tx: &mut Tx<'_>) -> Result<bool> {
    let newest = current_seq(tx.connection())?;
    let seen = connections_store::seen(tx.connection())?.unwrap_or(newest);
    let (events, is_reset) = match events_after(tx.connection(), seen, PAGE)? {
        Replay::Events(events) => (events, false),
        Replay::Reset => (Vec::new(), true),
    };
    let is_all = events.len() < PAGE as usize;
    let last = if is_all { newest } else { events.last().map_or(newest, |event| event.seq) };
    let changed: BTreeSet<ConnectionId> = if is_reset {
        connections(tx.connection())?.into_iter().map(|one| one.id).collect()
    } else {
        let changed = events.iter().filter(|event| event.kind == CONNECTION_CHANGED);
        changed.filter_map(|event| event.topic.strip_prefix("connection:")?.parse().ok()).collect()
    };
    for id in changed {
        go_on_for(tx, id)?;
    }
    for event in events.iter().filter(|event| event.kind == PULL_LINKED) {
        tell_of_pull(tx, event)?;
    }
    if is_all {
        stop_removed(tx)?;
        refresh(tx)?;
    }
    connections_store::save_seen(tx.connection(), last)?;
    Ok(is_all)
}

/// Also when the work has ended, because a pull request can appear a little later.
fn tell_of_pull(tx: &mut Tx<'_>, event: &Event) -> Result<()> {
    let id = event.topic.strip_prefix("pull:").and_then(|id| id.parse::<PullId>().ok());
    let agent_id = event.data.get("agent").and_then(|id| id.as_str()?.parse::<AgentId>().ok());
    let (Some(id), Some(agent_id)) = (id, agent_id) else { return Ok(()) };
    let agent = agent(tx.connection(), agent_id)?;
    let Some(owner) = agent.connection else { return Ok(()) };
    let request = connections_store::newest_for(tx.connection(), owner, agent_id, agent.project)?;
    let url = pull(tx.connection(), id)?.pull.summary.map(|summary| summary.url);
    tx.publish(NewEvent {
        topic: format!("connection:{owner}"),
        kind: "pull_request.opened",
        actor: None,
        data: json!({ "request": request, "url": url }),
    })
}

/// Once the user has taken back a key, nothing goes on in its name.
fn stop_removed(tx: &mut Tx<'_>) -> Result<()> {
    for request in connections_store::open(tx.connection(), None)? {
        let owner = rights(tx.connection(), request.connection);
        if !owner.is_err_and(|error| error.kind() == ErrorKind::Denied) {
            continue;
        }
        connections_callbacks_store::remove_all_of(tx.connection(), request.connection)?;
        let id = request.id;
        if let Err(error) = stop(tx, Caller::User, &request) {
            tracing::error!("the request {id} of a removed connection was not stopped: {error}");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;

    #[test]
    fn what_agents_say_and_its_own_news_wake_nobody() {
        let news = |topic: &str, kind: &str| {
            let (topic, kind) = (topic.into(), kind.into());
            News::of(&Event { seq: 1, at_ms: 0, topic, kind, actor: None, data: Value::Null })
        };
        assert_eq!(news("agent:x", "entry.text"), News::Never);
        assert_eq!(news("connection:x", "request.changed"), News::Never);
        assert_eq!(news("connection:x", "connection.changed"), News::Always);
        assert_eq!(news("agent:x", "turn.changed"), News::WithWork);
    }
}
