//! Finds the agent that a command is for.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use huxflux_kernel::{AgentId, CommandId, Error, RequestId, Result, TurnId};
use huxflux_protocol::{Input, StartTurn};
use serde_json::Value;
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use crate::{
    runner_agent::Agent,
    runner_commands::{Tools, lock},
};

const JOBS: usize = 64;

pub(crate) enum Job {
    Start { command: CommandId, start: Box<StartTurn>, stop: CancellationToken },
    Input { command: CommandId, turn: TurnId, message: Input },
    Answer { command: CommandId, turn: TurnId, question: RequestId, answer: Value },
}

pub(crate) struct Agents {
    tools: Arc<Tools>,
    known: Arc<Mutex<Known>>,
}

#[derive(Default)]
pub(crate) struct Known {
    /// An agent ends its program when its place here is dropped.
    pub(crate) agents: HashMap<AgentId, Place>,
    /// Those that have started or are about to.
    pub(crate) turns: HashMap<TurnId, KnownTurn>,
}

pub(crate) struct Place {
    jobs: mpsc::Sender<Job>,
    folder: PathBuf,
}

pub(crate) struct KnownTurn {
    agent: AgentId,
    /// Separate from the jobs, so that stopping never waits for anything.
    stop: CancellationToken,
}

impl Agents {
    pub(crate) fn new(tools: Arc<Tools>) -> Self {
        Self { tools, known: Arc::default() }
    }

    pub(crate) fn start(&self, command: CommandId, start: StartTurn) -> Result<()> {
        let (turn, agent, stop) = (start.turn, start.agent, CancellationToken::new());
        let folder = PathBuf::from(&start.folder);
        let mut known = lock(&self.known);
        let place = known.agents.entry(agent).or_insert_with(|| {
            let (jobs, waiting) = mpsc::channel(JOBS);
            let agent = Agent::new(agent, Arc::clone(&self.tools), Arc::downgrade(&self.known));
            tokio::spawn(agent.run(waiting));
            Place { jobs, folder: PathBuf::new() }
        });
        place.folder = folder;
        send(&place.jobs, Job::Start { command, start: Box::new(start), stop: stop.clone() })?;
        known.turns.insert(turn, KnownTurn { agent, stop });
        Ok(())
    }

    pub(crate) fn pass(&self, turn: TurnId, job: Job) -> Result<()> {
        let known = lock(&self.known);
        let agent = known.turns.get(&turn).ok_or_else(not_running)?.agent;
        send(&known.agents.get(&agent).ok_or_else(not_running)?.jobs, job)
    }

    pub(crate) fn stop(&self, turn: TurnId) -> Result<()> {
        lock(&self.known).turns.get(&turn).ok_or_else(not_running)?.stop.cancel();
        Ok(())
    }

    pub(crate) fn turns_of(&self, agent: AgentId) -> Vec<TurnId> {
        let known = lock(&self.known);
        known.turns.iter().filter(|(_, turn)| turn.agent == agent).map(|(id, _)| *id).collect()
    }

    /// Ends the program of this agent. False if it has a turn.
    pub(crate) fn end_idle(&self, agent: AgentId) -> bool {
        let mut known = lock(&self.known);
        if known.turns.values().any(|turn| turn.agent == agent) {
            return false;
        }
        known.agents.remove(&agent);
        true
    }

    /// How many have a turn.
    pub(crate) fn working(&self) -> u32 {
        u32::try_from(lock(&self.known).turns.len()).unwrap_or(u32::MAX)
    }

    /// Ends the idle programs that work in this folder.
    pub(crate) fn leave(&self, folder: &Path) -> Result<()> {
        let mut known = lock(&self.known);
        let Known { agents, turns } = &mut *known;
        let is_busy =
            turns.values().any(|turn| agents.get(&turn.agent).is_some_and(|at| at.folder == folder));
        if is_busy {
            return Err(Error::conflict("turn_running", "An agent is still working in this folder."));
        }
        agents.retain(|_, place| place.folder != folder);
        Ok(())
    }
}

fn send(jobs: &mpsc::Sender<Job>, job: Job) -> Result<()> {
    jobs.try_send(job).map_err(|_| Error::conflict("agent_busy", "The agent doesn't react. Stop it first."))
}

pub(crate) fn not_running() -> Error {
    Error::conflict("turn_not_running", "This turn isn't running on this machine.")
}
