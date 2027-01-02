//! Who may write to an agent, and who may stop it. Pure.

use huxflux_kernel::{AgentId, ConnectionId, Error, Result};
use huxflux_policy::Caller;

use crate::agents_model::{AgentRecord, agent_not_found};

/// An agent may talk to the agents it started or `leads`, and to the one that started it.
pub(crate) fn check_can_message(
    caller: Caller,
    agent: &AgentRecord,
    caller_started_by: Option<AgentId>,
    leads: bool,
) -> Result<()> {
    match caller {
        Caller::User => Ok(()),
        Caller::Agent(subject)
            if leads || agent.started_by == Some(subject.agent) || caller_started_by == Some(agent.id) =>
        {
            Ok(())
        }
        Caller::Outside(id) if is_started_by(agent, id) => Ok(()),
        Caller::Agent(_) | Caller::Outside(_) => Err(out_of_reach()),
    }
}

/// Itself, and not through one of its agents. A leader takes care of its own workers.
pub(crate) fn is_started_by(agent: &AgentRecord, id: ConnectionId) -> bool {
    agent.connection == Some(id) && agent.started_by.is_none()
}

pub(crate) fn check_can_stop(caller: Caller, agent: &AgentRecord, leads: bool) -> Result<()> {
    match caller {
        Caller::User => Ok(()),
        Caller::Agent(subject) if leads || agent.started_by == Some(subject.agent) => Ok(()),
        Caller::Outside(id) if agent.connection == Some(id) => Ok(()),
        Caller::Agent(_) | Caller::Outside(_) => Err(out_of_reach()),
    }
}

/// The same as for an agent that doesn't exist, so that nothing is given away.
fn out_of_reach() -> Error {
    agent_not_found()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use huxflux_kernel::{MachineId, WorkspaceId};
    use huxflux_policy::Subject;

    use super::*;
    use crate::agents_naming::NameSource;

    #[test]
    fn agents_reach_only_those_they_started_and_their_starter() {
        let record = |started_by| AgentRecord {
            id: AgentId::generate(),
            name: String::new(),
            name_source: NameSource::User,
            harness: String::new(),
            account: huxflux_kernel::Account::First,
            machine: MachineId::generate(),
            workspace: WorkspaceId::generate(),
            started_by,
            connection: None,
            settings: BTreeMap::new(),
            chosen_because: None,
        };
        let caller = |agent: &AgentRecord| Caller::Agent(Subject { agent: agent.id, project: None });
        let parent = record(None);
        let (child, sibling) = (record(Some(parent.id)), record(Some(parent.id)));

        assert!(check_can_message(caller(&parent), &child, None, false).is_ok());
        assert!(check_can_message(caller(&child), &parent, child.started_by, false).is_ok());
        assert!(check_can_message(caller(&child), &sibling, child.started_by, false).is_err());
        assert!(check_can_message(caller(&child), &sibling, child.started_by, true).is_ok());
        assert!(check_can_stop(caller(&parent), &child, false).is_ok());
        assert!(check_can_stop(caller(&child), &parent, false).is_err());
        assert!(check_can_stop(caller(&child), &parent, true).is_ok());
        assert!(check_can_stop(Caller::User, &child, false).is_ok());

        let (one, other) = (ConnectionId::generate(), ConnectionId::generate());
        let led = AgentRecord { connection: Some(one), ..child };
        let own = AgentRecord { connection: Some(one), ..parent };
        assert!(check_can_message(Caller::Outside(one), &own, None, false).is_ok());
        assert!(check_can_message(Caller::Outside(one), &led, None, false).is_err(), "it has a leader");
        assert!(check_can_stop(Caller::Outside(one), &led, false).is_ok());
        assert!(check_can_stop(Caller::Outside(other), &led, false).is_err());
        assert!(check_can_message(Caller::Outside(one), &sibling, None, false).is_err());
    }
}
