//! Changes the version of the hub, with a copy of its database, and goes back if the new one doesn't work.

use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    time::Duration,
};

#[cfg(unix)]
use anyhow::Context;
use huxflux_releases::{Attempt, Outcome, Programs, Version, running};
use jiff::Timestamp;
use tokio::{fs, sync::watch};

use crate::cli_settings::Settings;

/// A new version can have a lot to change in a large database.
pub(crate) const TO_START: Duration = Duration::from_mins(15);
/// A new version that works this long is kept.
pub(crate) const TRIAL: Duration = Duration::from_secs(10);

pub(crate) struct Switching {
    programs: Programs,
    hub_home: PathBuf,
    /// What the hub runs now.
    version: Version,
    trial: Option<Attempt>,
    /// Whether nothing is tried.
    pub(crate) is_settled: watch::Sender<bool>,
}

impl Switching {
    /// Also cleans up after a change that was interrupted, such as by turning the computer off.
    pub(crate) async fn prepare(settings: &Settings) -> Self {
        let (programs, hub_home) = (Programs::new(&settings.home), settings.hub().home);
        let mut switching = Self {
            programs,
            hub_home,
            version: running(),
            trial: None,
            is_settled: watch::Sender::new(true),
        };
        if let Some(attempt) = switching.programs.attempt().await {
            let is_done = switching.programs.current().await.as_ref() == Some(&attempt.to);
            switching.trial = Some(attempt);
            let problem =
                (!is_done).then(|| "The computer or Huxflux was stopped during the update.".to_owned());
            switching.finish(problem).await;
        }
        switching
    }

    pub(crate) fn is_trial(&self) -> bool {
        self.trial.is_some()
    }

    /// The program to start now. The hub must not be running.
    pub(crate) async fn to(&mut self, version: Version) -> Option<PathBuf> {
        let attempt = Attempt { from: self.version.clone(), to: version };
        if attempt.from == attempt.to {
            return None;
        }
        self.trial = Some(attempt.clone());
        self.is_settled.send_replace(false);
        match self.begin(&attempt).await {
            Ok(()) => {
                tracing::info!("the hub changes from version {} to {}", attempt.from, attempt.to);
                Some(self.programs.program(&attempt.to))
            }
            Err(error) => {
                self.finish(Some(format!("The update could not begin: {error:#}"))).await;
                None
            }
        }
    }

    async fn begin(&self, attempt: &Attempt) -> anyhow::Result<()> {
        // Before the note, which says that there is a whole copy.
        huxflux_hub::copy_database(&self.hub_home, self.programs.copy()).await?;
        self.programs.begin(attempt).await.map_err(|error| anyhow::anyhow!("{error}"))
    }

    /// The new version works.
    pub(crate) async fn keep(&mut self) {
        let Some(attempt) = &self.trial else { return };
        if let Err(error) = self.programs.make_current(&attempt.to).await {
            tracing::error!("the new version works, and can't be made the one to start next time: {error}");
        }
        self.version = attempt.to.clone();
        self.finish(None).await;
    }

    /// The new version doesn't work, and has ended.
    pub(crate) async fn go_back(&mut self, problem: String) {
        self.finish(Some(problem)).await;
    }

    async fn finish(&mut self, problem: Option<String>) {
        let Some(attempt) = self.trial.take() else { return };
        self.is_settled.send_replace(true);
        let copy = self.programs.copy();
        let cleaned = if let Some(problem) = &problem {
            tracing::error!("the hub stays at version {}: {problem}", attempt.from);
            huxflux_hub::go_back_to(copy, &self.hub_home).await
        } else {
            tracing::info!("the hub runs version {}", attempt.to);
            if let Err(error) = self.programs.keep_only(&[attempt.from.clone(), attempt.to.clone()]).await {
                tracing::warn!("older versions can't be deleted: {error}");
            }
            fs::remove_file(copy).await.map_err(Into::into)
        };
        if let Err(error) = cleaned {
            tracing::error!("the copy of the database from before the update: {error:#}");
            if problem.is_some() {
                // The note stays, so the next start tries this again.
                return;
            }
        }
        let outcome = Outcome { attempt, at: Timestamp::now(), problem };
        if let Err(error) = self.programs.end(&outcome).await {
            tracing::error!("how the update went can't be saved: {error}");
        }
    }
}

/// Without a code for pairing, which works only once.
#[cfg(unix)]
fn again(arguments: impl Iterator<Item = OsString>) -> Vec<OsString> {
    let (mut kept, mut is_code) = (Vec::new(), false);
    for argument in arguments {
        let was_code = std::mem::replace(&mut is_code, argument == "--code");
        let has_code = argument.to_str().is_some_and(|text| text.starts_with("--code="));
        if !was_code && !is_code && !has_code {
            kept.push(argument);
        }
    }
    kept
}

/// Takes the place of this process, so whatever watches it sees no end.
#[cfg(unix)]
#[expect(clippy::disallowed_methods, reason = "nothing else runs any more")]
pub(crate) fn start_again(program: &Path) -> anyhow::Result<()> {
    let mut next = std::process::Command::new(program);
    let error = std::os::unix::process::CommandExt::exec(next.args(again(std::env::args_os().skip(1))));
    Err(error).with_context(|| format!("start {}", program.display()))
}

#[cfg(not(unix))]
pub(crate) fn start_again(_: &Path) -> anyhow::Result<()> {
    anyhow::bail!("Huxflux can't update itself on this system")
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_used_only_once() {
        let given = ["runner", "--code", "1234", "--name", "desk", "--code=5678", "--code-file", "a"];
        let kept = again(given.into_iter().map(Into::into));
        assert_eq!(kept, ["runner", "--name", "desk", "--code-file", "a"]);
    }
}
