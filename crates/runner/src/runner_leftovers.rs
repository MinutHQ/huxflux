//! Ends what a chat left running once the user is done with it.

use std::time::Duration;

use futures_util::future::join_all;
use huxflux_kernel::{Result, TurnId};
use huxflux_processes::stop;
use huxflux_protocol::StopPrograms;
use tokio::time::sleep;

use crate::{runner_commands::Runner, runner_processes::PATIENCE, runner_starters::Who};

const LOOK_AGAIN: Duration = Duration::from_millis(100);

impl Runner {
    /// `before` are the turns that the agent had when the hub asked for this.
    pub(crate) async fn stop_programs(&self, asked: StopPrograms, before: Vec<TurnId>) -> Result<()> {
        let StopPrograms { workspace, agent } = asked;
        while self.agents.turns_of(agent).iter().any(|turn| before.contains(turn)) {
            sleep(LOOK_AGAIN).await;
        }
        // The chat may be back by now, and then this is its new work.
        if !self.agents.end_idle(agent) {
            return Ok(());
        }
        self.terminals.close_scripts(workspace);
        let processes = &self.tools.processes;
        let found = match processes.inner.read(false).await {
            Ok(found) => found,
            Err(error) if error.code() == crate::runner_processes::NOT_SUPPORTED => return Ok(()),
            Err(error) => return Err(error),
        };
        if !self.agents.turns_of(agent).is_empty() {
            return Ok(());
        }
        let in_use = self.terminals.in_use(workspace);
        let left = found.iter().filter(|one| {
            one.starter.workspace == workspace
                && match one.starter.who {
                    Who::Agent(_) => true,
                    Who::Terminal(id) | Who::Setup(id) | Who::SignIn(id) => !in_use.contains(&id),
                }
        });
        join_all(left.map(|one| stop(one.program.top, PATIENCE))).await;
        processes.inner.news.notify_one();
        Ok(())
    }
}
