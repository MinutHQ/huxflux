use std::collections::BTreeSet;

use huxflux_agents::{TurnState, agent, is_active, last_turns, waiting_messages};
use huxflux_attention::needs;
use huxflux_kernel::{AgentId, Result};
use huxflux_tasks::{CheckState, Filter, Task, TaskState, tasks};
use huxflux_tools::role;
use huxflux_workspaces::shown_workspaces;
use rusqlite::Connection;

use crate::{
    notifications_model::Overview,
    notifications_notice::{News, Notice, Topic},
    notifications_store,
    notifications_way::Ways,
};

/// What the user has set up.
pub fn overview(connection: &Connection, ways: &Ways) -> Result<Overview> {
    Ok(Overview {
        ways: ways.describe(),
        devices: notifications_store::devices(connection)?,
        choices: notifications_store::choices(connection)?,
        quiet_hours: notifications_store::quiet_hours(connection)?,
    })
}

/// Something that a device could be told now.
#[derive(Clone, Debug)]
pub(crate) struct Current {
    pub(crate) notice: Notice,
    /// An app shows this agent now, so the user knows.
    pub(crate) is_watched: bool,
}

/// Worked out from what is saved, so nothing is missed while the hub is off.
pub(crate) fn current(connection: &Connection) -> Result<Vec<Current>> {
    let tasks = tasks(connection, &Filter::default())?;
    let mut notices: Vec<Notice> = needs(connection)?.into_iter().map(Notice::from).collect();
    notices.extend(finished(connection, &tasks)?);
    notices.extend(tasks.into_iter().filter_map(failed_check));
    let shown = shown_workspaces(connection)?;
    let watched = |id: AgentId| agent(connection, id).map(|agent| shown.contains(&agent.workspace));
    let current = notices.into_iter().map(|notice| {
        let is_watched = notice.agent.map_or(Ok(false), watched)?;
        Ok(Current { notice, is_watched })
    });
    current.collect()
}

/// Agents that work for the user directly. Others report to their leader, their starter, an outside agent or on
/// their task.
fn finished(connection: &Connection, tasks: &[Task]) -> Result<Vec<Notice>> {
    let busy: BTreeSet<AgentId> = tasks.iter().filter_map(|task| Some(task.worker.as_ref()?.agent)).collect();
    let mut notices = Vec::new();
    for last in last_turns(connection)?.into_iter().filter(|last| last.state == TurnState::Finished) {
        let agent = agent(connection, last.agent)?;
        let reports_elsewhere = busy.contains(&agent.id)
            || agent.started_by.is_some()
            || agent.connection.is_some()
            || role(connection, agent.id)?.1.is_some();
        if reports_elsewhere
            || !waiting_messages(connection, agent.id)?.is_empty()
            || !is_active(connection, agent.id)?
        {
            continue;
        }
        notices.push(Notice {
            key: last.turn.to_string(),
            kind: Topic::News(News::Finished),
            title: agent.name,
            text: "It has finished.".into(),
            agent: Some(agent.id),
            task: None,
            project: None,
            pull: None,
            asked_by: None,
            answer_at: Some(format!("/v1/agents/{}/messages", agent.id)),
        });
    }
    Ok(notices)
}

fn failed_check(task: Task) -> Option<Notice> {
    let check = task.check.filter(|check| check.state == CheckState::Failed)?;
    if task.state != TaskState::Working {
        return None;
    }
    let names: Vec<_> =
        check.results.iter().filter(|result| !result.passed).map(|r| r.name.as_str()).collect();
    Some(Notice {
        key: format!("{}:check:{}", task.id, check.round),
        kind: Topic::News(News::CheckFailed),
        title: format!("#{} {}", task.number, task.title),
        text: format!("Didn't pass: {}", names.join(", ")),
        agent: task.worker.map(|worker| worker.agent),
        task: Some(task.id),
        project: task.project,
        pull: None,
        asked_by: None,
        answer_at: None,
    })
}
