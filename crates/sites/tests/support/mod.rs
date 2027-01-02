use std::collections::BTreeMap;

use huxflux_agents::{AgentsListener, NewAgent, create_agent};
use huxflux_kernel::{AgentId, MachineId};
use huxflux_policy::{Answer, Attempted, Caller, Decision, Scope, Subject, answer_request, waiting_requests};
use huxflux_profiles::{Access, set_access};
use huxflux_protocol::{AccessLevel, Browser, RunsIn};
use huxflux_sites::{Permit, use_site};
use huxflux_testkit::{Hub, hub_with_files};

pub(crate) const CHROME: Access =
    Access { runs_in: RunsIn::Machine, level: AccessLevel::Limited, profile: None, browser: Browser::Chrome };

pub(crate) struct World {
    pub(crate) hub: Hub,
    pub(crate) machine: MachineId,
}

pub(crate) fn as_agent(agent: AgentId) -> Caller {
    Caller::Agent(Subject { agent, project: None })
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
            huxflux_sites::MIGRATIONS,
        ];
        let hub = hub_with_files(&migrations, |files| AgentsListener::new(files.clone()));
        let machine = hub.pair().await;
        Self { hub, machine }
    }

    pub(crate) async fn agent(&self) -> AgentId {
        let new = NewAgent {
            account: None,
            name: Some("Ada".into()),
            message: None,
            harness: "claude".into(),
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
        id
    }

    pub(crate) async fn give(&self, agent: AgentId, access: Access) {
        let given = move |tx: &mut huxflux_store::Tx<'_>| {
            set_access(tx, Caller::User, Scope::Agent(agent), Some(access))
        };
        self.hub.write(given).await.unwrap();
    }

    pub(crate) async fn with_chrome(&self) -> AgentId {
        let agent = self.agent().await;
        self.give(agent, CHROME).await;
        agent
    }

    /// The sites that it may use now, or what it waits for, or why it may not.
    pub(crate) async fn uses(
        &self,
        agent: AgentId,
        site: Option<&'static str>,
    ) -> Result<Vec<String>, String> {
        match self.hub.write(move |tx| use_site(tx, as_agent(agent), site)).await {
            Ok(Attempted::Done(Permit { name, sites })) => {
                assert_eq!(name, "Ada");
                Ok(sites)
            }
            Ok(Attempted::NotAllowed(Decision::WaitingForUser(_))) => Err("waiting".into()),
            Ok(Attempted::NotAllowed(other)) => Err(format!("{other:?}")),
            Err(error) => Err(error.code().into()),
        }
    }

    /// Answers the only open question.
    pub(crate) async fn answer(&self, answer: Answer) {
        let waiting = self.hub.read(waiting_requests).await;
        let [request] = waiting.as_slice() else { panic!("{waiting:?}") };
        let id = request.id;
        self.hub.write(move |tx| answer_request(tx, Caller::User, id, answer)).await.unwrap();
    }

    pub(crate) async fn allow(&self, agent: AgentId, site: &'static str) {
        assert_eq!(self.uses(agent, Some(site)).await, Err("waiting".into()));
        self.answer(Answer::Approve).await;
        assert!(self.uses(agent, Some(site)).await.unwrap().contains(&site.to_owned()));
    }
}
