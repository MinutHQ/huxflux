use huxflux_kernel::{AgentId, Result, check_name};
use huxflux_policy::{Action, Attempt, Attempted, Caller, Decision, authorize};
use huxflux_store::{NewEvent, Tx};
use huxflux_workspaces::{NewWorkspace, create_workspace};

use crate::{
    agents_model::{AgentRecord, NewAgent},
    agents_store,
};

pub fn create_agent(tx: &mut Tx<'_>, caller: Caller, new: NewAgent) -> Result<Attempted<AgentId>> {
    let name = check_name(&new.name)?.to_owned();
    if new.direct || !new.settings.is_empty() {
        caller.require_user()?;
    }
    let place = new.repository.map_or_else(|| "an empty folder".into(), |id| id.to_string());
    let attempt = Attempt {
        action: Action::StartWorker,
        target: format!("{} on {} in {place} from {:?}: {name}", new.harness, new.machine, new.base),
        summary: format!("Start the worker \"{name}\" with {}.", new.harness),
        passed_gates: Vec::new(),
    };
    match authorize(tx, caller, attempt)? {
        Decision::Allowed => {}
        decision => return Ok(Attempted::NotAllowed(decision)),
    }

    let id = AgentId::generate();
    let text = id.to_string();
    let short = text.get(text.len().saturating_sub(8)..).unwrap_or(&text);
    let line = new.repository.filter(|_| !new.direct).map(|_| format!("huxflux/{short}"));
    let workspace = NewWorkspace { repository: new.repository, line, base: new.base, direct: new.direct };
    let workspace = create_workspace(tx, new.machine, workspace)?;
    let agent = AgentRecord {
        id,
        name,
        harness: new.harness,
        machine: new.machine,
        workspace,
        started_by: match caller {
            Caller::User => None,
            Caller::Agent(subject) => Some(subject.agent),
        },
        session: None,
        settings: new.settings,
    };
    agents_store::add_agent(tx.connection(), &agent)?;
    tx.publish(NewEvent {
        topic: format!("agent:{id}"),
        kind: "agent.created",
        actor: Some(caller.name()),
        data: serde_json::json!({ "name": agent.name, "started_by": agent.started_by }),
    })?;
    Ok(Attempted::Done(id))
}
