use std::collections::{BTreeMap, BTreeSet};

use huxflux_agents::{Agent, TurnState, agents, is_active, last_turns};
use huxflux_attention::needs;
use huxflux_crashes::{Series, worth_telling};
use huxflux_kernel::{AgentId, Result};
use huxflux_tasks::{CheckState, Filter, Task, TaskState, tasks};
use huxflux_workspaces::shown_workspaces;
use rusqlite::Connection;

use crate::{
    notifications_model::Overview,
    notifications_notice::{News, Notice, Topic},
    notifications_quiet::shown_time,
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
    /// The user has seen it, so no device has to show it any more. It can still be in "Needs you".
    pub(crate) is_read: bool,
}

/// Worked out from what is saved, so nothing is missed while the hub is off.
pub(crate) fn current(connection: &Connection, now_ms: i64) -> Result<Vec<Current>> {
    let tasks = tasks(connection, &Filter::default())?;
    let mut notices: Vec<Notice> = needs(connection)?.into_iter().map(Notice::from).collect();
    let agents: BTreeMap<AgentId, Agent> =
        agents(connection)?.into_iter().map(|agent| (agent.id, agent)).collect();
    notices.extend(finished(connection, &tasks, &agents)?);
    notices.extend(tasks.into_iter().filter_map(failed_check));
    let zone = notifications_store::quiet_hours(connection)?.map(|hours| hours.zone);
    notices.extend(worth_telling(connection, now_ms)?.iter().map(|series| crashed(series, zone.as_deref())));
    let shown = shown_workspaces(connection)?;
    let current = notices.into_iter().map(|notice| {
        let agent = notice.agent.and_then(|id| agents.get(&id));
        let is_watched = agent.is_some_and(|agent| shown.contains(&agent.workspace));
        // While the user looks at something, news about it is over. What waits for an answer isn't.
        let is_seen = is_watched && matches!(notice.kind, Topic::News(_));
        let is_chat_read = notice.kind.is_in_chat() && agent.is_some_and(|agent| !agent.reading.has_news);
        Current { notice, is_watched, is_read: is_seen || is_chat_read }
    });
    Ok(current.collect())
}

/// Agents that work for the user directly. Others report to their leader, their starter, an outside agent or on
/// their task.
fn finished(
    connection: &Connection,
    tasks: &[Task],
    agents: &BTreeMap<AgentId, Agent>,
) -> Result<Vec<Notice>> {
    let busy: BTreeSet<AgentId> = tasks.iter().filter_map(|task| Some(task.worker.as_ref()?.agent)).collect();
    let mut notices = Vec::new();
    for last in last_turns(connection)?.into_iter().filter(|last| last.state == TurnState::Finished) {
        let Some(agent) = agents.get(&last.agent) else { continue };
        let reports_elsewhere = busy.contains(&agent.id)
            || agent.started_by.is_some()
            || agent.connection.is_some()
            || agent.project.is_some();
        if reports_elsewhere || agent.waiting_messages > 0 {
            continue;
        }
        // Nobody is told about a chat that was read, so don't look at each of possibly thousands.
        if agent.reading.has_news && !is_active(connection, agent.id)? {
            continue;
        }
        notices.push(Notice {
            key: last.turn.to_string(),
            kind: Topic::News(News::Finished),
            title: agent.name.clone(),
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

fn crashed(series: &Series, zone: Option<&str>) -> Notice {
    let (computer, at) = (&series.computer, shown_time(series.last_ms, zone));
    let (title, text) = if series.is_hub() {
        // Not when it was last, which would change a message that the user has seen.
        let at = shown_time(series.first_ms, zone);
        ("Huxflux crashed and is running again", format!("On {computer}, {at}. The report is in the app."))
    } else {
        let text = format!("On {computer}, last {at}. The reports are in the app.");
        ("Huxflux crashes again and again", text)
    };
    Notice::crashed(format!("crash:{}", series.id), title.into(), text)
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
