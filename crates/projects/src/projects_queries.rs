use huxflux_agents::{busy_workers, choices, is_active, tokens_of_project};
use huxflux_kernel::{Link, ProjectId, Result};
use huxflux_tasks::project_gates;
use huxflux_tools::members;
use huxflux_workspaces::project_lines;
use rusqlite::Connection;

use crate::{
    projects_attention::{Attention, needs_attention},
    projects_flow::find,
    projects_model::{Project, ProjectRecord},
    projects_store,
};

/// Newest first, also those that are closed.
pub fn projects(connection: &Connection) -> Result<Vec<Project>> {
    let records = projects_store::projects(connection)?;
    records.into_iter().map(|record| describe(connection, record)).collect()
}

/// Those that need the user, without reading everything about the others.
pub fn waiting_projects(connection: &Connection) -> Result<Vec<Project>> {
    let mut waiting = Vec::new();
    for record in projects_store::projects(connection)? {
        if attention(connection, &record)?.is_some() {
            waiting.push(describe(connection, record)?);
        }
    }
    Ok(waiting)
}

fn attention(connection: &Connection, record: &ProjectRecord) -> Result<Option<Attention>> {
    let used = tokens_of_project(connection, record.id)?;
    Ok(needs_attention(record, used, is_active(connection, record.leader)?))
}

pub fn project(connection: &Connection, id: ProjectId) -> Result<Project> {
    describe(connection, find(connection, id)?)
}

fn describe(connection: &Connection, record: ProjectRecord) -> Result<Project> {
    let mut merges = projects_store::open_merges(connection, record.id)?;
    merges.extend(projects_store::failed_merges(connection, record.id)?);
    Ok(Project {
        needs_attention: attention(connection, &record)?,
        reached_at_ms: record.reached.map(|reached| reached.at_ms),
        agents: members(connection, record.id)?.into_iter().map(|(agent, _)| agent).collect(),
        busy_workers: busy_workers(connection, record.id)?,
        used: tokens_of_project(connection, record.id)?,
        lines: project_lines(connection, record.id)?,
        choices: choices(connection, Some(record.id))?,
        gates: project_gates(connection, record.id)?,
        merges: merges.into_iter().map(|record| record.merge).collect(),
        id: record.id,
        name: record.name,
        goal: record.goal,
        link: record.link.map(Link::to),
        state: record.state,
        leader: record.leader,
        workers: record.workers,
        tokens: record.tokens,
        preset: record.preset,
        proposed_at_ms: record.proposed_at_ms.filter(|_| record.proposal.is_some()),
        proposal: record.proposal,
        created_by: record.created_by,
        created_at_ms: record.created_at_ms,
    })
}
