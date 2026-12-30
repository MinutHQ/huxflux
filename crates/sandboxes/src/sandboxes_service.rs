//! Makes sandboxes what the user wants them to be, also after a crash of either side.

use std::{collections::BTreeMap, sync::Arc, time::Duration};

use huxflux_kernel::{Result, SandboxId, Service};
use huxflux_machines::renew_token;
use huxflux_protocol::{Event, Limits};
use huxflux_store::Store;
use tokio::{
    sync::broadcast::{Receiver, error::RecvError},
    time::sleep,
};
use tokio_util::sync::CancellationToken;

use crate::{
    sandboxes_kind::{Kinds, SandboxKind},
    sandboxes_model::{Sandbox, Step, steps},
    sandboxes_queries::{blueprint, sandboxes, save},
};

/// Nobody tells the hub when a sandbox ends by itself.
const LOOK_AGAIN: Duration = Duration::from_secs(30);
/// Events after which something else may be wanted. Its own, `sandbox.checked`, isn't one.
const NUDGES: [&str; 6] = [
    "sandbox.created",
    "sandbox.changed",
    "sandbox.removed",
    "profile.changed",
    "credential.changed",
    "machine.removed",
];

pub struct SandboxesService {
    pub store: Store,
    pub kinds: Kinds,
}

#[async_trait::async_trait]
impl Service for SandboxesService {
    fn name(&self) -> &'static str {
        "sandboxes"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        let mut events = self.store.subscribe();
        let mut applied = BTreeMap::new();
        let work = async {
            loop {
                for kind in self.kinds.all() {
                    if let Err(error) = self.settle(kind, &mut applied).await {
                        tracing::error!("looking after {} sandboxes failed: {error}", kind.name());
                    }
                }
                tokio::select! { () = nudge(&mut events) => {}, () = sleep(LOOK_AGAIN) => {} }
            }
        };
        tokio::select! { () = work => {}, () = stop.cancelled() => {} }
        Ok(())
    }
}

async fn nudge(events: &mut Receiver<Arc<Event>>) {
    loop {
        match events.recv().await {
            Ok(event) if !NUDGES.contains(&event.kind.as_str()) => {}
            Ok(_) | Err(RecvError::Lagged(_)) => return,
            Err(RecvError::Closed) => return std::future::pending().await,
        }
    }
}

impl SandboxesService {
    async fn settle(&self, kind: &dyn SandboxKind, applied: &mut BTreeMap<SandboxId, Limits>) -> Result<()> {
        let name = kind.name();
        let mine = move |connection: &rusqlite::Connection| {
            let all = sandboxes(connection)?.into_iter().filter(|one| one.kind == name);
            Ok(all.map(|one| (blueprint(connection, one.clone()), one)).collect::<Vec<_>>())
        };
        let mine = self.store.read(mine).await?;
        if mine.is_empty() && kind.check().await.is_err() {
            return Ok(());
        }
        let found = match kind.list().await {
            Ok(found) => found,
            Err(error) => {
                let why = kind.check().await.err().unwrap_or_else(|| error.message().to_owned());
                for (_, one) in mine.into_iter().filter(|(_, one)| one.is_wanted) {
                    self.report(one, false, Some(why.clone())).await?;
                }
                return Ok(());
            }
        };
        // Without its limits, one may not run at all.
        let limits = |(blueprint, one): &(Result<_>, Sandbox)| {
            let known = blueprint.as_ref().ok().map(|known: &crate::Blueprint| known.limits.clone());
            (one.id, known.filter(|_| one.is_wanted))
        };
        let steps: BTreeMap<_, _> =
            steps(&mine.iter().map(limits).collect(), &found, applied).into_iter().collect();
        for (id, _) in steps.iter().filter(|(_, step)| **step == Step::Remove) {
            applied.remove(id);
            if let Err(error) = kind.remove(*id).await {
                tracing::warn!("deleting the files of a sandbox failed: {error}");
            }
        }
        for (blueprint, one) in mine {
            let is_running = found.iter().any(|found| found.id == one.id && found.is_running);
            let (is_running, problem) = match (steps.get(&one.id), blueprint) {
                (Some(Step::Start { is_new }), Ok(mut blueprint)) => {
                    applied.remove(&one.id);
                    if *is_new {
                        let machine = one.machine;
                        blueprint.token = Some(self.store.write(move |tx| renew_token(tx, machine)).await?);
                    }
                    match kind.start(&blueprint).await {
                        Ok(()) => {
                            applied.insert(one.id, blueprint.limits);
                            (true, None)
                        }
                        Err(error) => (is_running, Some(error.message().to_owned())),
                    }
                }
                (Some(Step::Stop), blueprint) => {
                    applied.remove(&one.id);
                    let stopped = kind.stop(one.id).await;
                    let why = blueprint.err().filter(|_| one.is_wanted);
                    (stopped.is_err(), stopped.err().or(why).map(|error| error.message().to_owned()))
                }
                (_, Err(error)) if one.is_wanted => (is_running, Some(error.message().to_owned())),
                _ => (is_running, None),
            };
            self.report(one, is_running, problem).await?;
        }
        Ok(())
    }

    /// The user may have changed or removed it since.
    async fn report(&self, seen: Sandbox, is_running: bool, problem: Option<String>) -> Result<()> {
        if (seen.is_running, &seen.problem) == (is_running, &problem) {
            return Ok(());
        }
        let work = move |tx: &mut huxflux_store::Tx<'_>| {
            let now = sandboxes(tx.connection())?.into_iter().find(|one| one.id == seen.id);
            now.map_or(Ok(()), |now| {
                save(tx, "sandbox.checked", None, &Sandbox { is_running, problem, ..now })
            })
        };
        self.store.write(work).await
    }
}
