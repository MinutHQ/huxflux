use std::collections::BTreeMap;

use huxflux_kernel::{LocalhostId, MachineId, WorkspaceId};
use huxflux_protocol::{PortReach, RunningProcess, ShownPlace, StartedBy};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// A device of the user that has the ports of a workspace at its own `localhost`. Ends when that device says so or goes
/// away, when somebody closes it, and when the workspace or the app goes away.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct Localhost {
    pub id: LocalhostId,
    pub workspace: WorkspaceId,
    pub machine: MachineId,
    /// The `id` of the app on that device, as in `/v1/clients`.
    pub client: String,
    pub opened_at_ms: i64,
}

/// A port of a workspace where a program listens.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
pub struct LocalhostPort {
    pub port: u16,
    /// Of the program that has run longest, if several have this port.
    pub process: String,
    #[schema(example = "npm run dev")]
    pub name: String,
    pub started_by: StartedBy,
    /// Who can connect to it on its own machine.
    pub reach: PortReach,
}

/// What the answer to `POST /v1/localhost` tells, one after the other.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum LocalhostNews {
    /// The first one.
    On {
        id: LocalhostId,
        /// Listens for a few seconds. An app that reads this word there is on the same computer as the workspace.
        place: Option<ShownPlace>,
    },
    /// At the start, and after each change.
    Ports {
        /// By number.
        ports: Vec<LocalhostPort>,
        /// Why `ports` can be old, such as `machine_not_connected`.
        problem: Option<String>,
    },
    /// The last one. Without it, the connection was only lost.
    Off { reason: OffReason },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum OffReason {
    /// The user ended it, maybe on another device.
    Closed,
    /// The same app asked for the same workspace again.
    Replaced,
    /// The workspace can't be used any more.
    WorkspaceGone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, ToSchema)]
pub(crate) struct NewLocalhost {
    pub(crate) workspace: WorkspaceId,
}

/// `processes` begin with the one that has run longest. A later one never takes a port from it.
pub(crate) fn ports_of(processes: Vec<RunningProcess>) -> Vec<LocalhostPort> {
    let mut ports = BTreeMap::new();
    for RunningProcess { id, name, started_by, ports: open, .. } in processes {
        for open in open {
            ports.entry(open.port).or_insert_with(|| LocalhostPort {
                port: open.port,
                process: id.clone(),
                name: name.clone(),
                started_by,
                reach: open.reach,
            });
        }
    }
    ports.into_values().collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use huxflux_protocol::OpenPort;

    use super::*;

    pub(crate) fn process(id: &str, workspace: WorkspaceId, ports: &[u16]) -> RunningProcess {
        let open = |port: &u16| OpenPort { port: *port, reach: PortReach::Closed };
        RunningProcess {
            id: id.into(),
            workspace,
            started_by: StartedBy::Agent,
            terminal: None,
            name: format!("name of {id}"),
            command: String::new(),
            started_at_ms: 0,
            memory: 0,
            processes: 1,
            ports: ports.iter().map(open).collect(),
            agent_idle_since_ms: None,
            left_running: false,
        }
    }

    #[test]
    fn a_later_program_takes_no_port_from_an_earlier_one() {
        let here = WorkspaceId::generate();
        let all = vec![process("first", here, &[3000]), process("second", here, &[80, 3000])];
        let ports: Vec<_> = ports_of(all).into_iter().map(|one| (one.port, one.process)).collect();
        assert_eq!(ports, [(80, "second".into()), (3000, "first".into())]);
    }
}
