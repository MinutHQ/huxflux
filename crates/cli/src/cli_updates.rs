//! What the hub and the runner need from this program to change to another version.

use std::{
    env::var_os,
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError, atomic::Ordering},
};

use huxflux_hub::{Updates, Ways};
use huxflux_kernel::{Error, Result};
use huxflux_protocol::UpdateMachine;
use huxflux_releases::{
    Attempt, Channel, Order, Outcome, Programs, Source, Version, running, running_program,
};
use huxflux_runner::Progress;
use jiff::Timestamp;
use tokio_util::sync::CancellationToken;

use crate::{cli_sandboxes::IN_SANDBOX, cli_settings::Settings};

const ANOTHER_WAY: &str = "This copy of Huxflux was installed in another way, so it can't update itself.";

/// For the hub.
#[expect(clippy::print_stdout, reason = "for the process that started this one")]
pub(crate) async fn ways(settings: &Settings, has_parent: bool) -> anyhow::Result<Updates> {
    let (version, programs) = (running(), Programs::new(&settings.home));
    let is_ours = programs.has(&running_program()?).await;
    let cannot = if !is_ours {
        Some(ANOTHER_WAY)
    } else if !has_parent {
        Some("Only a hub that runs next to a runner can update itself. Start it with `huxflux start`.")
    } else {
        None
    };
    // Someone who builds Huxflux has no version that could be compared.
    let source = if version == Version::new(0, 0, 0) { None } else { Some(settings.source()?) };
    let order = Arc::new(|order: Order| println!("{order}"));
    Ok(Updates::new(Ways { version, source, programs, cannot: cannot.map(Into::into), order }))
}

#[derive(Debug)]
enum Place {
    /// Another process started it, and starts both again.
    NextToHub,
    /// It starts itself again.
    Alone(CancellationToken),
    /// It gets its programs from the hub's computer.
    Sandbox,
}

/// For a runner.
#[derive(Debug)]
pub(crate) struct RunnerUpdates {
    place: Place,
    programs: Programs,
    source: Source,
    next: Mutex<Option<PathBuf>>,
}

impl RunnerUpdates {
    pub(crate) async fn prepare(
        settings: &Settings,
        has_parent: bool,
        stop: CancellationToken,
    ) -> anyhow::Result<Self> {
        let place = match (var_os(IN_SANDBOX).is_some(), has_parent) {
            (true, _) => Place::Sandbox,
            (false, true) => Place::NextToHub,
            (false, false) => Place::Alone(stop),
        };
        let programs = Programs::new(&settings.home);
        if let (Place::Alone(_), Some(attempt)) = (&place, programs.attempt().await)
            && attempt.to != running()
        {
            let problem = Some("The new version didn't reach the hub.".to_owned());
            let ended = programs.end(&Outcome { attempt, at: Timestamp::now(), problem }).await;
            ended.map_err(|error| anyhow::anyhow!("{error}"))?;
        }
        Ok(Self { place, programs, source: settings.source()?, next: Mutex::default() })
    }

    /// The program that takes the place of this one.
    pub(crate) fn next(&self) -> Option<PathBuf> {
        self.next.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    async fn download(&self, wanted: &UpdateMachine, progress: &Progress) -> Result<()> {
        let another_way = || Error::conflict("cannot_update", ANOTHER_WAY);
        if !self.programs.has(&running_program()?).await {
            return Err(another_way());
        }
        let failed =
            self.programs.outcome().await.filter(|last| last.attempt.to.to_string() == wanted.version);
        if let Some(problem) = failed.and_then(|last| last.problem) {
            return Err(Error::conflict("update_failed", problem));
        }
        let release = match &wanted.release {
            Some(signed) => self.source.read(signed)?,
            None => self.newest().await?,
        };
        if release.version.to_string() != wanted.version {
            return Err(Error::conflict("another_version", "The hub's version can't be found any more."));
        }
        let size = release.programs.get(&huxflux_releases::target()).map_or(0, |program| program.size);
        progress.size.store(size, Ordering::Relaxed);
        self.programs.add(&self.source, &release, |done| progress.done.store(done, Ordering::Relaxed)).await
    }

    async fn newest(&self) -> Result<huxflux_releases::Release> {
        let channel = if running().pre.is_empty() { Channel::Stable } else { Channel::Beta };
        let newest = self.source.newest(channel).await?;
        Ok(newest.ok_or_else(|| Error::not_found("no_release", "There is no version to download."))?.0)
    }

    async fn keep(&self, attempt: Attempt) -> Result<()> {
        self.programs.make_current(&attempt.to).await?;
        self.programs.keep_only(&[attempt.from.clone(), attempt.to.clone()]).await?;
        self.programs.end(&Outcome { attempt, at: Timestamp::now(), problem: None }).await
    }
}

#[async_trait::async_trait]
impl huxflux_runner::Updates for RunnerUpdates {
    async fn prepare(&self, wanted: &UpdateMachine, progress: &Progress) -> Result<()> {
        match self.place {
            Place::NextToHub => Ok(()),
            Place::Alone(_) => self.download(wanted, progress).await,
            Place::Sandbox => {
                Err(Error::conflict("cannot_update", "A sandbox gets the new version when it starts again."))
            }
        }
    }

    #[expect(clippy::print_stdout, reason = "for the process that started this one")]
    async fn start(&self, version: &str) -> Result<()> {
        match &self.place {
            Place::NextToHub => println!("{}", Order::Finish),
            Place::Alone(stop) => {
                let attempt = Attempt { from: running(), to: version.parse()? };
                self.programs.begin(&attempt).await?;
                *self.next.lock().unwrap_or_else(PoisonError::into_inner) =
                    Some(self.programs.program(&attempt.to));
                stop.cancel();
            }
            Place::Sandbox => {}
        }
        Ok(())
    }

    async fn works(&self) {
        if !matches!(self.place, Place::Alone(_)) {
            return;
        }
        let attempt = self.programs.attempt().await.filter(|attempt| attempt.to == running());
        if let Some(attempt) = attempt
            && let Err(error) = self.keep(attempt).await
        {
            tracing::error!("the new version works, and can't be made the one to start next time: {error}");
        }
    }
}
