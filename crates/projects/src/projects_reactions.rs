//! What events mean for a project: work to merge, and news that its leader needs.
//!
//! Looks at how things are now, because more may have happened since the event.

use std::str::FromStr;

use huxflux_agents::{
    Activity, TurnResult, TurnState, agent, agent_in, tokens_of_project, turn_result, waits_for_secret,
};
use huxflux_kernel::{AgentId, ProjectId, Result, TaskId, WorkspaceId};
use huxflux_policy::waiting_requests;
use huxflux_protocol::Event;
use huxflux_store::Tx;
use huxflux_tasks::{Filter, Task, TaskState, Unblocker, finished_tasks, task, task_of, tasks};
use huxflux_tools::role;
use huxflux_workspaces::merges;
use serde_json::Value;

use crate::{
    projects_attention::runs_low,
    projects_merging::{about, add, checked_work, go_on_merging, merge_ended},
    projects_model::ProjectState,
    projects_news::{quote, tell_leader},
    projects_reached,
    projects_store::{self, Urgency},
};

/// Finished tasks to look at after events were missed.
const RECENT: u32 = 200;

fn field<T: FromStr>(event: &Event, name: &str) -> Option<T> {
    event.data.get(name)?.as_str()?.parse().ok()
}

fn subject<T: FromStr>(event: &Event) -> Option<T> {
    event.topic.split_once(':')?.1.parse().ok()
}

fn has_changed(event: &Event, name: &str) -> bool {
    let changed = event.data.get("changed").and_then(Value::as_array);
    changed.is_some_and(|names| names.iter().any(|changed| changed == name))
}

/// Most events, such as every piece of text, mean nothing here and cost no write.
pub(crate) fn matters(event: &Event) -> bool {
    let state = event.data.get("state").and_then(Value::as_str).unwrap_or_default();
    match event.kind.as_str() {
        "task.created" | "agent.tokens_used" => field::<ProjectId>(event, "project").is_some(),
        "task.changed" => field::<ProjectId>(event, "project").is_some() && has_changed(event, "stage"),
        "turn.changed" => matches!(state, "finished" | "failed" | "stopped"),
        "message.changed" => state != "waiting",
        "message.sent" => event.actor.as_deref() == Some("user"),
        "workspace.merge_changed" => state != "merging",
        // It may be open again, with news that has waited. A new one has the goal for its leader.
        "approval.answered" | "project.created" | "project.changed" => true,
        _ => false,
    }
}

pub(crate) fn react(tx: &mut Tx<'_>, event: &Event) -> Result<()> {
    let project = match event.kind.as_str() {
        "task.created" | "task.changed" => task_changed(tx, event)?,
        "turn.changed" => match subject(event) {
            Some(agent) => turn_ended(tx, agent)?,
            None => None,
        },
        "message.changed" => message_changed(tx, event)?,
        "message.sent" => match subject(event) {
            Some(agent) => user_wrote(tx, agent)?,
            None => None,
        },
        "workspace.merge_changed" => merge_changed(tx, event)?,
        "agent.tokens_used" => match field(event, "project") {
            Some(project) => tokens_used(tx, project)?,
            None => None,
        },
        "approval.answered" => match subject(event) {
            Some(agent) => role(tx.connection(), agent)?.1,
            None => None,
        },
        _ => None,
    };
    match project {
        // Tasks and agents can name a project that doesn't exist.
        Some(id) => match projects_store::project(tx.connection(), id)? {
            Some(project) => go_on_merging(tx, &project),
            None => Ok(()),
        },
        None => Ok(()),
    }
}

fn task_changed(tx: &mut Tx<'_>, event: &Event) -> Result<Option<ProjectId>> {
    let (Some(id), Some(project)) = (field::<TaskId>(event, "id"), field::<ProjectId>(event, "project"))
    else {
        return Ok(None);
    };
    let Some(record) = projects_store::project(tx.connection(), project)? else { return Ok(None) };
    let task = task(tx.connection(), id)?.task;
    // Whatever the leader was to hear about this task is out of date.
    projects_store::forget_news(tx.connection(), project, &about(Some(id)))?;
    if task.state == TaskState::Done {
        if event.data.get("state") != Some(&Value::from("done")) {
            return Ok(Some(project));
        }
        if let Some(work) = checked_work(tx.connection(), &task)? {
            add(tx, &record, work)?;
            return Ok(Some(project));
        }
    }
    let by_leader = event.actor.as_deref() == Some(record.leader.to_string().as_str());
    let by_user = event.actor.as_deref() == Some("user");
    if let Some((text, urgency)) =
        task_news(&task, event.kind == "task.created", by_user).filter(|_| !by_leader)
    {
        projects_store::add_news(tx.connection(), project, &about(Some(id)), &text, urgency)?;
    }
    Ok(Some(project))
}

/// What to say about a task, and how urgent it is.
fn task_news(task: &Task, is_new: bool, by_user: bool) -> Option<(String, Urgency)> {
    let named = format!("#{} \"{}\"", task.number, task.title);
    match task.state {
        TaskState::Done => Some((
            format!("{named} is done. It has no work that was checked and could be merged."),
            Urgency::IfUseful,
        )),
        TaskState::Blocked => {
            let blocked = task.blocked.as_ref().filter(|blocked| blocked.waits_for == Unblocker::Leader)?;
            Some((format!("{named} is blocked and needs you: {}", quote(&blocked.reason)), Urgency::Now))
        }
        TaskState::Closed => Some((format!("The user closed {named}."), Urgency::WithOthers)),
        TaskState::Planned | TaskState::Ready if by_user && is_new => {
            Some((format!("The user added {named}."), Urgency::Now))
        }
        TaskState::Planned | TaskState::Ready if by_user => {
            Some((format!("The user opened {named} again."), Urgency::Now))
        }
        TaskState::Planned | TaskState::Ready if is_new => {
            Some((format!("A worker added {named}."), Urgency::WithOthers))
        }
        TaskState::Planned | TaskState::Ready | TaskState::Working | TaskState::Checking => None,
    }
}

/// A worker that stops without saying that its task is finished would otherwise be forgotten.
fn turn_ended(tx: &mut Tx<'_>, id: AgentId) -> Result<Option<ProjectId>> {
    let connection = tx.connection();
    let (_, Some(project)) = role(connection, id)? else { return Ok(None) };
    let Some(record) = projects_store::project(connection, project)? else { return Ok(None) };
    let worker = agent(connection, id)?;
    // At a usage limit it isn't idle: the user is asked, and then it goes on.
    let has_ended = worker.activity == Activity::Idle && worker.waiting_messages == 0;
    let asks = waiting_requests(connection)?.iter().any(|request| request.agent == id)
        || waits_for_secret(connection, id)?;
    if id == record.leader || !has_ended || asks {
        return Ok(Some(project));
    }
    let Some(turn) = turn_result(connection, id)? else { return Ok(Some(project)) };
    let own = match task_of(connection, id)? {
        Some(own) => Some(task(connection, own)?.task),
        None => None,
    };
    let of_leader = turn.asked_by == Some(record.leader);
    if let Some(text) = stopped_news(&worker.name, id, own.as_ref(), &turn, of_leader) {
        projects_store::add_news(connection, project, &about_agent(id, own.as_ref()), &text, Urgency::Now)?;
    }
    Ok(Some(project))
}

fn about_agent(id: AgentId, task: Option<&Task>) -> String {
    task.map_or_else(|| format!("agent:{id}"), |task| about(Some(task.id)))
}

fn stopped_news(
    name: &str,
    id: AgentId,
    task: Option<&Task>,
    turn: &TurnResult,
    of_leader: bool,
) -> Option<String> {
    let what = match task {
        Some(task) if task.state == TaskState::Working => {
            format!("The worker \"{name}\" ({id}) stopped, but #{} is not finished.", task.number)
        }
        None if of_leader => format!("The worker \"{name}\" ({id}) has answered."),
        _ => return None,
    };
    let said = turn.reply.as_deref().map(quote).filter(|said| !said.is_empty());
    match (turn.state, &turn.failure) {
        // The user or the leader stopped it, so nobody has to be told.
        (TurnState::Stopped, _) => None,
        (_, Some(failure)) => Some(format!("{what} Its last turn failed: {}", failure.message)),
        _ => Some(said.map_or(what.clone(), |said| format!("{what} It said: {said}"))),
    }
}

fn user_wrote(tx: &mut Tx<'_>, to: AgentId) -> Result<Option<ProjectId>> {
    if let Some(project) = projects_store::led_by(tx.connection(), to)? {
        projects_reached::seen(tx, &project)?;
    }
    Ok(None)
}

/// News counts as told once the leader has received it, and not when it was sent.
fn message_changed(tx: &mut Tx<'_>, event: &Event) -> Result<Option<ProjectId>> {
    let Some(leader) = subject::<AgentId>(event) else { return Ok(None) };
    let Some(message) = event.data.get("id").and_then(Value::as_str) else { return Ok(None) };
    if event.data.get("state") == Some(&Value::from("delivered")) {
        projects_store::news_received(tx.connection(), message)?;
        return Ok(None);
    }
    // It isn't sent again by itself, or a broken start would repeat forever.
    projects_store::take_back_news(tx.connection(), message, false)?;
    Ok(role(tx.connection(), leader)?.1)
}

fn merge_changed(tx: &mut Tx<'_>, event: &Event) -> Result<Option<ProjectId>> {
    let Some(workspace) = subject::<WorkspaceId>(event) else { return Ok(None) };
    let ended = merges(tx.connection(), workspace)?
        .into_iter()
        .find(|merge| event.data.get("id") == Some(&Value::from(merge.id.to_string())));
    if let Some(merge) = ended
        && let Some(project) = merge_ended(tx, &merge)?
    {
        return Ok(Some(project));
    }
    // Another merge in the same workspace can wait for this one.
    match agent_in(tx.connection(), workspace)? {
        Some(agent) => Ok(role(tx.connection(), agent)?.1),
        None => Ok(None),
    }
}

fn tokens_used(tx: &mut Tx<'_>, id: ProjectId) -> Result<Option<ProjectId>> {
    let Some(record) = projects_store::project(tx.connection(), id)? else { return Ok(None) };
    let Some(most) = record.tokens.filter(|most| record.warned != Some(*most)) else { return Ok(None) };
    let used = tokens_of_project(tx.connection(), id)?;
    if !runs_low(used, most) {
        return Ok(None);
    }
    projects_store::save_warned(tx.connection(), id, most)?;
    let text = format!(
        "The project has used {} of its {most} tokens. Finish what matters most, or propose a higher limit \
         with `start_project`.",
        used.new
    );
    projects_store::add_news(tx.connection(), id, "tokens", &text, Urgency::Now)?;
    Ok(Some(id))
}

/// Some events are gone, because the hub was off for long. What was missed is found from the tasks.
pub(crate) fn catch_up(tx: &mut Tx<'_>) -> Result<()> {
    for record in projects_store::projects(tx.connection())? {
        if record.state == ProjectState::Closed {
            continue;
        }
        let filter = Filter { project: Some(record.id), ..Filter::default() };
        let started = |state| matches!(state, TaskState::Working | TaskState::Blocked | TaskState::Checking);
        if tasks(tx.connection(), &filter)?.iter().any(|task| started(task.state)) {
            let text = "The hub was off and may have missed something. Look at the project.";
            projects_store::add_news(tx.connection(), record.id, "missed", text, Urgency::Now)?;
        }
        for sent in projects_store::open_merges(tx.connection(), record.id)? {
            let known = merges(tx.connection(), sent.merge.workspace)?;
            for merge in known {
                merge_ended(tx, &merge)?;
            }
        }
    }
    for task in finished_tasks(tx.connection(), None, RECENT)? {
        let Some(id) = task.project.filter(|_| task.state == TaskState::Done) else { continue };
        if let Some(record) = projects_store::project(tx.connection(), id)?
            && let Some(work) = checked_work(tx.connection(), &task)?
        {
            add(tx, &record, work)?;
        }
    }
    for record in projects_store::projects(tx.connection())? {
        go_on_merging(tx, &record)?;
    }
    Ok(())
}

/// Comes after all reactions, so that what happened together is one message. Says whether some of it waits.
pub(crate) fn tell_leaders(tx: &mut Tx<'_>) -> Result<bool> {
    for project in projects_store::projects_with_news(tx.connection())? {
        tell_leader(tx, &project)?;
    }
    let left = projects_store::projects_with_news(tx.connection())?;
    Ok(left.iter().any(|project| project.state.is_open()))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn event(kind: &str, data: Value) -> Event {
        Event { seq: 1, at_ms: 0, topic: "x:y".into(), kind: kind.into(), actor: None, data }
    }

    #[test]
    fn events_that_mean_nothing_for_projects_cost_no_write() {
        let project = ProjectId::generate();
        for (kind, data, expected) in [
            ("entry.text", json!({}), false),
            ("turn.changed", json!({ "state": "working" }), false),
            ("turn.changed", json!({ "state": "failed" }), true),
            ("message.sent", json!({}), false),
            ("project.created", json!({}), true),
            ("task.changed", json!({ "project": project, "changed": ["title"] }), false),
            ("task.changed", json!({ "project": project, "changed": ["stage"] }), true),
            ("task.changed", json!({ "project": null, "changed": ["stage"] }), false),
            ("agent.tokens_used", json!({ "project": null }), false),
            ("workspace.merge_changed", json!({ "state": "merging" }), false),
            ("workspace.merge_changed", json!({ "state": "conflicts" }), true),
        ] {
            assert_eq!(matters(&event(kind, data.clone())), expected, "{kind} {data}");
        }
    }

    #[test]
    fn a_worker_that_was_stopped_on_purpose_is_no_news() {
        let turn = |state, failure| TurnResult { state, failure, asked_by: None, reply: Some("Hi".into()) };
        let id = AgentId::generate();
        let news = |turn: &TurnResult, of_leader| stopped_news("a", id, None, turn, of_leader);
        let finished = turn(TurnState::Finished, None);
        assert_eq!(news(&turn(TurnState::Stopped, None), true), None);
        assert_eq!(news(&finished, false), None, "the user talks to it");
        assert_eq!(news(&finished, true), Some(format!("The worker \"a\" ({id}) has answered. It said: Hi")));
        let failure = huxflux_protocol::Failure { code: "x".into(), message: "Broken.".into() };
        let failed = news(&turn(TurnState::Failed, Some(failure)), true).unwrap();
        assert!(failed.ends_with("Its last turn failed: Broken."), "{failed}");
    }
}
