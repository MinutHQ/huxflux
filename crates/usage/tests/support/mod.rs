use std::collections::BTreeMap;

use huxflux_agents::{AgentsListener, NewAgent, NewMessage, create_agent, send_message};
use huxflux_kernel::{Account, AgentId, MachineId, ProjectId, TurnId};
use huxflux_policy::{Attempted, Caller};
use huxflux_protocol::{
    Cost, Outcome, PREPARE_WORKSPACE, PrepareWorkspace, START_TURN, StartTurn, TURN_COST, TURN_ENDED,
    TURN_TOKENS, TokenUse, TurnCost, TurnEnded, TurnStarted, TurnTokens, WorkspacePrepared,
};
use huxflux_store::Clock;
use huxflux_testkit::{Hub, Runner, hub_with_clock};
use huxflux_tools::{Role, set_role};
use huxflux_usage::{Period, Sum, TurnUsage, UsageListener, of_agent, of_turns, period};
use jiff::Timestamp;

pub(crate) struct World {
    pub(crate) hub: Hub,
    pub(crate) runner: Runner,
    pub(crate) machine: MachineId,
    pub(crate) clock: Clock,
}

pub(crate) fn usd(micros: u64) -> Cost {
    Cost { currency: "USD".into(), micros }
}

/// 800 from the cache, 100 written to it, 60 new and 40 said.
pub(crate) fn thousand() -> TokenUse {
    TokenUse {
        total: 1000,
        input: Some(60),
        cache_read: Some(800),
        cache_written: Some(100),
        output: Some(40),
    }
}

impl World {
    pub(crate) async fn new() -> Self {
        let migrations = [
            huxflux_policy::MIGRATIONS,
            huxflux_profiles::MIGRATIONS,
            huxflux_access::MIGRATIONS,
            huxflux_machines::MIGRATIONS,
            huxflux_files::MIGRATIONS,
            huxflux_sandboxes::MIGRATIONS,
            huxflux_workspaces::MIGRATIONS,
            huxflux_tools::MIGRATIONS,
            huxflux_agents::MIGRATIONS,
            huxflux_usage::MIGRATIONS,
        ];
        let clock = Clock::stopped_at("2026-12-30T12:10:00Z".parse().unwrap());
        let listener = |files: &huxflux_files::Files| UsageListener(AgentsListener::new(files.clone()));
        let hub = hub_with_clock(&migrations, listener, clock.clone());
        let machine = hub.pair().await;
        let runner = hub.connect(machine).await;
        Self { hub, runner, machine, clock }
    }

    pub(crate) async fn agent(&mut self, harness: &str, project: Option<ProjectId>) -> AgentId {
        self.agent_with((harness, None), project).await
    }

    pub(crate) async fn agent_with(
        &mut self,
        (harness, account): (&str, Option<Account>),
        project: Option<ProjectId>,
    ) -> AgentId {
        let new = NewAgent {
            account,
            name: Some("worker".into()),
            message: None,
            harness: harness.into(),
            machine: self.machine,
            repository: None,
            base: None,
            project: None,
            direct: false,
            access: None,
            settings: BTreeMap::default(),
        };
        let created = self.hub.write(move |tx| create_agent(tx, Caller::User, new)).await.unwrap();
        let Attempted::Done(id) = created else { panic!("not allowed") };
        if project.is_some() {
            self.join(id, project).await;
        }
        let (command, _) = self.runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
        self.runner.done(command, &WorkspacePrepared { folder: format!("/w/{id}") }).await;
        id
    }

    pub(crate) async fn join(&self, agent: AgentId, project: Option<ProjectId>) {
        self.hub.write(move |tx| set_role(tx, agent, Role::Worker, project)).await.unwrap();
    }

    pub(crate) async fn begin(&mut self, agent: AgentId) -> TurnId {
        let new = NewMessage { text: "go".into(), ..NewMessage::default() };
        self.hub.write(move |tx| send_message(tx, Caller::User, agent, new)).await.unwrap();
        let (command, start) = self.runner.expect::<StartTurn>(START_TURN).await;
        self.runner.done(command, &TurnStarted { session: Some("s1".into()) }).await;
        start.turn
    }

    pub(crate) async fn end(&mut self, turn: TurnId, outcome: Outcome) {
        self.runner.say(TURN_ENDED, &TurnEnded { turn, outcome }).await;
    }

    pub(crate) async fn uses(&mut self, turn: TurnId, used: TokenUse) {
        self.runner.say(TURN_TOKENS, &TurnTokens { turn, used }).await;
    }

    pub(crate) async fn has_cost(&mut self, turn: TurnId, session: &str, from_start: bool, sum: Cost) {
        self.runner.say(TURN_COST, &TurnCost { turn, session: session.into(), from_start, sum }).await;
    }

    pub(crate) async fn sum(&self, agent: AgentId) -> Sum {
        self.hub.read(move |connection| of_agent(connection, agent)).await.sum
    }

    pub(crate) async fn turns(&self, agent: AgentId) -> Vec<TurnUsage> {
        self.hub.read(move |connection| of_turns(connection, agent, None, 10)).await
    }

    pub(crate) async fn period(&self, days: u16, zone: &'static str) -> Period {
        let now: Timestamp = self.clock.now();
        self.hub.read(move |connection| period(connection, days, Some(zone), now)).await
    }
}
