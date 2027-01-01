//! Changes to another version once nothing is disturbed by it. How, is up to the program that has the runner.

use std::{
    fmt,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use huxflux_kernel::Result;
use huxflux_protocol::{ListProcesses, MachineUpdate, UpdateMachine, UpdateStep};

use crate::runner_commands::{Runner, lock};

/// Until what failed is tried again.
const AFTER_FAILURE: Duration = Duration::from_mins(10);

/// How far a download is, in bytes.
#[derive(Debug, Default)]
pub struct Progress {
    pub done: AtomicU64,
    pub size: AtomicU64,
}

#[async_trait::async_trait]
pub trait Updates: fmt::Debug + Send + Sync {
    /// Gets the version ready next to the one that runs.
    async fn prepare(&self, wanted: &UpdateMachine, progress: &Progress) -> Result<()>;
    /// Starts it instead of this one. Nothing works here any more.
    async fn start(&self, version: &str) -> Result<()>;
    /// This version reached the hub, so it works.
    async fn works(&self);
}

#[derive(Default)]
pub(crate) struct Update(Mutex<Option<Going>>);

struct Going {
    version: String,
    progress: Arc<Progress>,
    /// Missing while it gets ready.
    ready: Option<Result<(), (Instant, String)>>,
}

impl Update {
    /// Whether it has to be prepared.
    fn begin(&self, version: &str) -> Option<Arc<Progress>> {
        let mut going = lock(&self.0);
        if let Some(Going { version: known, ready, .. }) = &*going
            && known == version
            && !matches!(ready, Some(Err((at, _))) if at.elapsed() > AFTER_FAILURE)
        {
            return None;
        }
        let progress = Arc::<Progress>::default();
        *going = Some(Going { version: version.into(), progress: Arc::clone(&progress), ready: None });
        Some(progress)
    }

    fn prepared(&self, version: &str, result: Result<()>) {
        if let Some(going) = &mut *lock(&self.0)
            && going.version == version
        {
            going.ready = Some(result.map_err(|error| (Instant::now(), error.message().to_owned())));
        }
    }

    /// `None` once it is ready.
    fn state(&self) -> Option<MachineUpdate> {
        let going = lock(&self.0);
        let Going { progress, ready, .. } = going.as_ref()?;
        match ready {
            Some(Ok(())) => None,
            Some(Err((_, problem))) => Some(MachineUpdate { problem: Some(problem.clone()), step: None }),
            None => {
                let read = |number: &AtomicU64| number.load(Ordering::Relaxed);
                let step = UpdateStep::Downloading { done: read(&progress.done), size: read(&progress.size) };
                Some(MachineUpdate { step: Some(step), problem: None })
            }
        }
    }
}

impl Runner {
    pub(crate) async fn update(&self, wanted: UpdateMachine) -> Result<MachineUpdate> {
        let Some(updates) = self.tools.setup.updates.clone() else {
            let problem = Some("Huxflux can't update itself on this machine.".into());
            return Ok(MachineUpdate { step: None, problem });
        };
        if let Some(progress) = self.update.begin(&wanted.version) {
            let (update, updates, wanted) = (Arc::clone(&self.update), Arc::clone(&updates), wanted.clone());
            tokio::spawn(async move {
                let prepared = updates.prepare(&wanted, &progress).await;
                update.prepared(&wanted.version, prepared);
            });
        }
        if let Some(state) = self.update.state() {
            return Ok(state);
        }
        let programs = self.tools.processes.list(ListProcesses::default()).await?.len();
        let programs = u32::try_from(programs).unwrap_or(u32::MAX);
        let agents = self.agents.working();
        let step = if agents > 0 || wanted.spare_programs && programs > 0 {
            UpdateStep::Waiting { agents, programs }
        } else {
            tracing::info!("nothing is disturbed now, so version {} starts", wanted.version);
            updates.start(&wanted.version).await?;
            UpdateStep::Starting
        };
        Ok(MachineUpdate { step: Some(step), problem: None })
    }
}
