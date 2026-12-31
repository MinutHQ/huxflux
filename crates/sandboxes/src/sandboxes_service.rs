//! Makes sandboxes what the user wants them to be, also after a crash of either side.

use std::{sync::Arc, time::Duration};

use futures_util::future::join_all;
use huxflux_kernel::Service;
use huxflux_protocol::Event;
use huxflux_store::Store;
use tokio::{
    sync::broadcast::{Receiver, error::RecvError},
    time::sleep,
};
use tokio_util::sync::CancellationToken;

use crate::{
    sandboxes_kind::{Kinds, SandboxKind, Surroundings},
    sandboxes_report::report_unknown,
    sandboxes_rest::look_at_sleepers,
    sandboxes_settle::Settling,
};

/// Nobody tells the hub when a sandbox ends by itself.
const LOOK_AGAIN: Duration = Duration::from_secs(30);
/// After these, one can have to wake or be awake.
const STIRS: [&str; 2] = ["machine.command_queued", "machine.connected"];
/// While there should be none at a cloud service.
const LOOK_SELDOM: Duration = Duration::from_mins(10);
/// Events after which something else may be wanted. Its own, such as `sandbox.checked`, aren't.
const NUDGES: [&str; 13] = [
    "sandbox.created",
    "sandbox.changed",
    "sandbox.leaving",
    "sandbox.removing",
    "sandbox.unwanted",
    "sandbox.waking",
    "profile.changed",
    "credential.changed",
    "credential.given",
    "credential.removed",
    "credential.taken_back",
    "machine.removed",
    "remote.changed",
];

pub struct SandboxesService {
    pub store: Store,
    pub kinds: Kinds,
    pub around: Arc<dyn Surroundings>,
}

#[async_trait::async_trait]
impl Service for SandboxesService {
    fn name(&self) -> &'static str {
        "sandboxes"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        let mut kinds = self.kinds.clone();
        let work = async {
            kinds.ready().await;
            loop {
                let all = kinds.all();
                if let Err(error) = report_unknown(&self.store, &all).await {
                    tracing::error!("looking for sandboxes without a kind failed: {error}");
                }
                // Each by itself, so that a slow service doesn't hold up the others.
                let looking = async {
                    join_all(all.into_iter().map(|kind| self.look_after(kind))).await;
                    std::future::pending::<()>().await;
                };
                tokio::select! { () = looking => {}, () = kinds.changed() => {} }
            }
        };
        tokio::select! { () = work => {}, () = self.wake() => {}, () = stop.cancelled() => {} }
        Ok(())
    }
}

impl SandboxesService {
    /// By itself, so that nothing that takes long at a service holds it up.
    async fn wake(&self) {
        let mut events = self.store.subscribe();
        loop {
            if let Err(error) = look_at_sleepers(&self.store).await {
                tracing::error!("looking for sandboxes to wake failed: {error}");
            }
            tokio::select! { () = one_of(&mut events, &STIRS) => {}, () = sleep(LOOK_AGAIN) => {} }
        }
    }

    async fn look_after(&self, kind: Arc<dyn SandboxKind>) {
        let mut events = self.store.subscribe();
        let is_away = kind.abilities().is_away();
        let mut settling = Settling::new(self.store.clone(), kind, Arc::clone(&self.around));
        loop {
            let has_any = match settling.settle().await {
                Ok(has_any) => has_any,
                Err(error) => {
                    tracing::error!("looking after sandboxes failed: {error}");
                    true
                }
            };
            let wait = if is_away && !has_any { LOOK_SELDOM } else { LOOK_AGAIN };
            tokio::select! { () = one_of(&mut events, &NUDGES) => settling.try_at_once(), () = sleep(wait) => {} }
        }
    }
}

async fn one_of(events: &mut Receiver<Arc<Event>>, wanted: &[&str]) {
    loop {
        match events.recv().await {
            Ok(event) if !wanted.contains(&event.kind.as_str()) => {}
            Ok(_) | Err(RecvError::Lagged(_)) => return,
            Err(RecvError::Closed) => return std::future::pending().await,
        }
    }
}
