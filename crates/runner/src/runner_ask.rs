//! Questions to a model that belong to no agent, such as what to call some work.

use std::{sync::Arc, time::Duration};

use huxflux_harness::Start;
use huxflux_kernel::{Error, Result};
use huxflux_protocol::{Answered, Ask};
use tokio::{sync::Semaphore, time::timeout};

use crate::{runner_commands::Tools, runner_limits::Spot, runner_mentions::name_files};

/// Each one is a program that takes memory while it runs.
const AT_ONCE: usize = 2;
/// The first start may download the program.
const LIMIT: Duration = Duration::from_mins(5);

pub(crate) struct Asking {
    tools: Arc<Tools>,
    places: Semaphore,
}

impl Asking {
    pub(crate) fn new(tools: Arc<Tools>) -> Self {
        Self { tools, places: Semaphore::new(AT_ONCE) }
    }

    pub(crate) async fn ask(&self, Ask { harness, account, model, text, limits }: Ask) -> Result<Answered> {
        let _place = self.places.acquire().await.map_err(Error::internal)?;
        let harness = self.tools.harness(&harness, account).await?;
        // Always the same one, because harnesses keep notes about every folder they were in.
        let folder = self.tools.setup.home.join("questions");
        tokio::fs::create_dir_all(&folder).await?;
        // It quotes what others wrote, and a harness could open a file that is named there.
        let text = name_files(text, &folder, false).await?;
        let place = Spot { name: "questions", folder: &folder, notes: None, more_folders: Vec::new() };
        let limited = self.tools.limit_harness(&harness, account, &limits, place, None).await?;
        let launch = limited.as_ref().map(|limited| limited.launch.clone());
        let start = Start { folder, launch, ..Start::default() };
        let answer = timeout(LIMIT, huxflux_harness::ask(&harness, start, model.as_deref(), &text)).await;
        let answer =
            answer.map_err(|_| Error::conflict("no_answer", "The model took too long to answer."))??;
        Ok(Answered { text: answer.text, tokens: answer.tokens })
    }
}
