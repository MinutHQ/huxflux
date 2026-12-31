//! Looks at everything that runs here, for all agents at once, and tells the hub when something changed.

use std::{collections::HashSet, sync::Arc, time::Duration};

use huxflux_kernel::AgentId;
use huxflux_protocol::WORKSPACE_PROCESSES;
use jiff::Timestamp;
use tokio::time::{Instant, sleep, sleep_until};

use crate::{
    runner_buffer::{Buffer, Write},
    runner_commands::lock,
    runner_processes::{Busy, Found, Inner, NOT_SUPPORTED},
    runner_starters::{Seen, Who},
};

/// While something can start.
const OFTEN: Duration = Duration::from_secs(1);
/// While nobody works or types, and nothing has changed.
const SELDOM: Duration = Duration::from_millis(1900);
const RESTLESS: Duration = Duration::from_secs(10);

impl Inner {
    fn is_restless(&self, now: Instant) -> bool {
        let places = lock(&self.places);
        let is_recent = |at: Instant| now.duration_since(at) < RESTLESS;
        places.typed.is_some_and(is_recent) || places.all.values().any(|place| place.busy == Busy::Yes)
    }

    fn is_empty(&self) -> bool {
        lock(&self.places).all.is_empty()
    }

    /// Those that worked at any time since this was asked last.
    fn worked(&self) -> HashSet<AgentId> {
        let mut places = lock(&self.places);
        let of_agent = |who| if let Who::Agent(id) = who { Some(id) } else { None };
        let worked = places.all.values_mut().filter_map(|place| {
            let busy = place.busy;
            if busy == Busy::UntilNow {
                place.busy = Busy::No;
            }
            of_agent(place.starter.who).filter(|_| busy != Busy::No)
        });
        worked.collect()
    }

    /// So that agents know it without looking themselves.
    fn remember(&self, found: &[Found], now: Instant) {
        let seen = lock(&self.seen);
        let working = found.iter().filter(|one| seen.is_settled(one.program.top));
        let starters: HashSet<_> = working.map(|one| one.starter.who).collect();
        drop(seen);
        for place in lock(&self.places).all.values_mut() {
            if starters.contains(&place.starter.who) {
                place.last_work = Some(now);
            }
        }
    }
}

/// Tells the hub when something changed. Does nothing at all while nothing runs.
pub(crate) async fn watch(inner: Arc<Inner>, buffer: Buffer) {
    let mut last_change = Instant::now();
    loop {
        let began = Instant::now();
        let found = match inner.read(false).await {
            Ok(found) => found,
            Err(error) if error.code() == NOT_SUPPORTED => return,
            Err(error) => {
                tracing::warn!(%error, "can't read what runs on this machine");
                sleep(RESTLESS).await;
                continue;
            }
        };
        let worked = inner.worked();
        let seen = found.iter().map(|one| Seen {
            workspace: one.starter.workspace,
            process: one.program.top,
            ports: inner.ports(&one.program),
            is_agent_idle: matches!(one.starter.who, Who::Agent(id) if !worked.contains(&id)),
        });
        let now_ms = Timestamp::now().as_millisecond();
        let told = lock(&inner.seen).read(seen.collect(), began.into_std(), now_ms);
        inner.remember(&found, Instant::now());
        if !told.is_empty() {
            last_change = began;
        }
        for one in told {
            let Ok(data) = serde_json::to_value(one) else { continue };
            // Fails only when the runner is stopping.
            if buffer.add(Write::Event { kind: WORKSPACE_PROCESSES, data }).await.is_err() {
                return;
            }
        }
        if found.is_empty() && inner.is_empty() {
            inner.news.notified().await;
        } else {
            let is_restless = inner.is_restless(began) || began.duration_since(last_change) < RESTLESS;
            let pause = if is_restless { OFTEN } else { SELDOM };
            tokio::select! {
                () = sleep_until(began + pause) => {}
                () = inner.news.notified() => sleep_until(began + OFTEN).await,
            }
        }
    }
}
