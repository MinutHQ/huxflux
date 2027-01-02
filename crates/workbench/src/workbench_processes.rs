use std::{collections::HashMap, time::Duration};

use axum::{Extension, Json, extract::State, http::StatusCode};
use futures_util::future::join_all;
use huxflux_agents::agents;
use huxflux_kernel::{AgentId, MachineId, ProjectId, Result, WorkspaceId};
use huxflux_machines::{Live, machines};
use huxflux_policy::Caller;
use huxflux_protocol::{LIST_PROCESSES, ListProcesses, RunningProcess, STOP_PROCESS, StopProcess};
use huxflux_web::{Failed, Query, Snapshot, Web};
use huxflux_workspaces::workspaces_on;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use utoipa_axum::{router::OpenApiRouter, routes};

use crate::workbench_place::{PATIENCE, Place, id};

/// One slow machine shouldn't hold up what the others say.
const SHORT: Duration = Duration::from_secs(5);

pub(crate) fn routes() -> OpenApiRouter<Web> {
    OpenApiRouter::new().routes(routes!(list)).routes(routes!(stop))
}

/// All of these must fit.
#[derive(Clone, Copy, Debug, Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
struct Wanted {
    machine: Option<MachineId>,
    workspace: Option<WorkspaceId>,
    agent: Option<AgentId>,
    project: Option<ProjectId>,
}

#[derive(Debug, Serialize, ToSchema)]
struct ProcessList {
    /// Longest running first.
    processes: Vec<ListedProcess>,
    /// These can have more.
    missing: Vec<SilentMachine>,
}

#[derive(Debug, Serialize, ToSchema)]
struct ListedProcess {
    machine: MachineId,
    /// Whose workspace it is, also if the user started it there.
    agent: Option<AgentId>,
    project: Option<ProjectId>,
    #[serde(flatten)]
    process: RunningProcess,
}

/// A machine that can't say what runs there.
#[derive(Debug, Serialize, ToSchema)]
struct SilentMachine {
    machine: MachineId,
    /// Such as `machine_not_connected`, or `not_supported` if its system can't be asked.
    code: String,
    message: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Owner {
    agent: Option<AgentId>,
    project: Option<ProjectId>,
}

type Owners = HashMap<WorkspaceId, Owner>;

/// List what agents, terminals and setup scripts started and still runs, with the ports where it listens. The machines
/// are asked now. `workspace.processes_changed` and `machine.connected` say when it is worth asking again. The first one
/// has a count of what is `left_running`.
#[utoipa::path(get, path = "/v1/processes", tag = "workbench", params(Wanted),
    responses((status = 200, body = Snapshot<ProcessList>)))]
async fn list(
    State(web): State<Web>,
    Extension(live): Extension<Live>,
    Extension(caller): Extension<Caller>,
    Query(wanted): Query<Wanted>,
) -> Result<Json<Snapshot<ProcessList>>, Failed> {
    caller.require_user()?;
    web.look(ask_machines(&web, &live, wanted)).await
}

async fn ask_machines(web: &Web, live: &Live, wanted: Wanted) -> Result<ProcessList> {
    let places = web.store.read(move |connection| places(connection, wanted)).await?;
    let content = ListProcesses { workspace: wanted.workspace };
    let ask = async |(machine, owners): (MachineId, Owners)| {
        let answer = live.ask::<Vec<RunningProcess>>(machine, LIST_PROCESSES, &content, SHORT).await;
        (machine, owners, answer)
    };
    let mut list = ProcessList { processes: Vec::new(), missing: Vec::new() };
    for (machine, owners, answer) in join_all(places.into_iter().map(ask)).await {
        match answer {
            Ok(processes) => list.processes.extend(owned(machine, &owners, processes)),
            Err(error) => list.missing.push(SilentMachine {
                machine,
                code: error.code().into(),
                message: error.message().into(),
            }),
        }
    }
    list.processes.sort_by_key(|one| one.process.started_at_ms);
    Ok(list)
}

/// Stop a process and all that it started. It is asked first, and ended by force after 5 seconds.
#[utoipa::path(delete, path = "/v1/workspaces/{id}/processes/{process}", tag = "workbench",
    params(("id" = WorkspaceId, Path), ("process" = String, Path, description = "The `id` from the list")),
    responses((status = 204)))]
async fn stop(
    State(web): State<Web>,
    Extension(live): Extension<Live>,
    Extension(caller): Extension<Caller>,
    axum::extract::Path((workspace, process)): axum::extract::Path<(String, String)>,
) -> Result<StatusCode, Failed> {
    let place = Place::find(&web, live, caller, id(&workspace)?).await?;
    place.ask::<()>(STOP_PROCESS, &StopProcess { workspace: place.id, process }, PATIENCE).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The workspaces that are wanted, by the machine that has them.
fn places(connection: &Connection, wanted: Wanted) -> Result<Vec<(MachineId, Owners)>> {
    let of_agents: Owners = agents(connection)?
        .into_iter()
        .map(|agent| (agent.workspace, Owner { agent: Some(agent.id), project: agent.project }))
        .collect();
    let mut places = Vec::new();
    for machine in machines(connection)?.into_iter().map(|machine| machine.id) {
        if wanted.machine.is_some_and(|id| id != machine) {
            continue;
        }
        let of_it = workspaces_on(connection, machine)?.into_iter().map(|one| {
            let nobody = Owner { agent: None, project: None };
            (one.id, of_agents.get(&one.id).copied().unwrap_or(nobody))
        });
        let owners: Owners = of_it.filter(|(id, owner)| fits(wanted, *id, *owner)).collect();
        if !owners.is_empty() {
            places.push((machine, owners));
        }
    }
    Ok(places)
}

fn fits(wanted: Wanted, id: WorkspaceId, owner: Owner) -> bool {
    wanted.workspace.is_none_or(|wanted| wanted == id)
        && wanted.agent.is_none_or(|wanted| owner.agent == Some(wanted))
        && wanted.project.is_none_or(|wanted| owner.project == Some(wanted))
}

/// A machine only gets to speak about the workspaces that it has.
fn owned(
    machine: MachineId,
    owners: &Owners,
    processes: Vec<RunningProcess>,
) -> impl Iterator<Item = ListedProcess> {
    processes.into_iter().filter_map(move |process| {
        let Owner { agent, project } = *owners.get(&process.workspace)?;
        Some(ListedProcess { machine, agent, project, process })
    })
}

#[cfg(test)]
mod tests {
    use huxflux_protocol::StartedBy;

    use super::*;

    #[test]
    fn every_wish_has_to_fit() {
        let (id, agent, project) =
            (WorkspaceId::generate(), Some(AgentId::generate()), Some(ProjectId::generate()));
        let owner = Owner { agent, project };
        let all = Wanted { machine: None, workspace: None, agent: None, project: None };
        assert!(fits(all, id, owner));
        assert!(fits(Wanted { workspace: Some(id), agent, project, ..all }, id, owner));
        for other in [
            Wanted { workspace: Some(WorkspaceId::generate()), ..all },
            Wanted { agent: Some(AgentId::generate()), workspace: Some(id), ..all },
            Wanted { project: Some(ProjectId::generate()), agent, ..all },
        ] {
            assert!(!fits(other, id, owner), "{other:?}");
        }
        assert!(!fits(Wanted { project, ..all }, id, Owner { project: None, ..owner }));
    }

    #[test]
    fn a_machine_can_not_speak_about_the_workspaces_of_another() {
        let process = |workspace| RunningProcess {
            id: "1-1".into(),
            workspace,
            started_by: StartedBy::Agent,
            terminal: None,
            name: String::new(),
            command: String::new(),
            started_at_ms: 0,
            memory: 0,
            processes: 1,
            ports: Vec::new(),
            agent_idle_since_ms: None,
            left_running: false,
        };
        let own = WorkspaceId::generate();
        let owners = Owners::from([(own, Owner { agent: None, project: None })]);
        let said = vec![process(WorkspaceId::generate()), process(own)];
        let listed = owned(MachineId::generate(), &owners, said);
        assert_eq!(listed.map(|one| one.process.workspace).collect::<Vec<_>>(), [own]);
    }
}
