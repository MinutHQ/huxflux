//! What tasks, projects and the work for outside agents need, besides what their agents ask.

use huxflux_access::connections;
use huxflux_agents::tokens_of_connection;
use huxflux_kernel::Result;
use huxflux_projects::waiting_projects;
use huxflux_tasks::{Attention, Filter, tasks, without_closed};
use rusqlite::Connection;
use serde_json::json;

use crate::{
    attention_answers::{Answer, Method, Takes, to_agent},
    attention_model::{Kind, Need},
    attention_queries::asked_by,
};

pub(crate) fn work(connection: &Connection) -> Result<Vec<Need>> {
    let mut needs = Vec::new();
    for task in tasks(connection, &Filter { needs_attention: true, ..Filter::default() })? {
        let at = format!("/v1/tasks/{}", task.id);
        let (kind, text, at, answers) = match task.needs_attention {
            Some(Attention::Blocked) => {
                let (reason, at) = (task.blocked.map(|blocked| blocked.reason), format!("{at}/state"));
                let go_on = Answer::post("Go on", &at, json!({ "to": "working" }));
                let answers = vec![go_on.can_have("/text", "Message", Takes::Text {})];
                (Kind::Blocked, reason.unwrap_or_default(), at, answers)
            }
            Some(Attention::Review) => {
                let at = format!("{at}/review");
                let answers = vec![
                    Answer::post("Accept", &at, json!({ "approve": true })),
                    Answer::post("Ask for changes", &at, json!({ "approve": false })).needs(
                        "/comment",
                        "What has to be different",
                        Takes::Text {},
                    ),
                ];
                (Kind::Review, "The work waits for your review.".into(), at, answers)
            }
            Some(Attention::WorkerStopped) => {
                let Some(worker) = &task.worker else { continue };
                let at = format!("/v1/agents/{}/messages", worker.agent);
                let text = "Its worker stopped, but hasn't finished the task.";
                (Kind::Stuck, text.into(), at.clone(), to_agent(&at))
            }
            Some(Attention::WorkerGone) => {
                let at = format!("{at}/assign");
                let answers = vec![
                    Answer::post("Start a new worker", &at, json!({ "to": "new" }))
                        .needs("/machine", "Machine", Takes::Machine {})
                        .needs("/harness", "Coding agent", Takes::Harness {}),
                    Answer::post("Choose another agent", &at, json!({ "to": "agent" })).needs(
                        "/agent",
                        "Agent",
                        Takes::Agent {},
                    ),
                ];
                (Kind::Stuck, "Its worker was removed.".into(), at, answers)
            }
            Some(Attention::NeverReady) => {
                let rest = json!({ "depends_on": without_closed(connection, task.id)? });
                let answers = vec![Answer::post("Don't wait for it", &at, rest)];
                (Kind::Stuck, "It waits for a task that was closed.".into(), at, answers)
            }
            Some(Attention::Repository) => {
                let answer = Answer::post("Choose", &at, json!({}));
                let answers = vec![answer.needs("/repository", "Repository", Takes::Repository {})];
                (Kind::Repository, "Choose the repository it belongs in.".into(), at, answers)
            }
            // The agent's own question or request is in the list already.
            Some(Attention::Question | Attention::Approval) | None => continue,
        };
        // Another round of work can need the user again.
        let round = task.check.map_or(0, |check| check.round);
        let key = format!("{}:{}:{round}", task.id, kind.as_str());
        needs.push(Need {
            agent: task.worker.as_ref().map(|worker| worker.agent),
            task: Some(task.id),
            project: task.project,
            answer_at: Some(at),
            answers,
            ..Need::new(kind, key, format!("#{} {}", task.number, task.title), text)
        });
    }
    Ok(needs)
}

const REACHED: &str = "All its tasks are done. Look at the result, then close it or say what comes next.";
const REACHED_BUT_NOT_MERGED: &str =
    "All its tasks are done, but not all work could be merged. Look at the result.";

/// What a project needs, besides its agents and tasks.
pub(crate) fn led_work(connection: &Connection) -> Result<Vec<Need>> {
    let mut needs = Vec::new();
    for project in waiting_projects(connection)? {
        let id = project.id;
        let at = format!("/v1/projects/{id}");
        let (kind, about, text, at, answers) = match project.needs_attention {
            Some(huxflux_projects::Attention::Proposal) => {
                let since = project.proposed_at_ms.unwrap_or_default();
                let at = format!("{at}/proposal");
                let no = Answer::post("Decline", &at, json!({ "answer": "decline" }));
                let answers = vec![
                    Answer::post("Approve", &at, json!({ "answer": "approve" })),
                    no.can_have("/comment", "What should be different", Takes::Text {}),
                ];
                (Kind::Proposal, since.to_string(), "Its leader waits for your answer.", at, answers)
            }
            Some(huxflux_projects::Attention::TokensUsedUp) => {
                let most = project.tokens.unwrap_or_default();
                let text = "It has used up its tokens, so nothing starts.";
                let more = Takes::Number { at_least: project.used.new.max(most) + 1 };
                let answer = Answer::post("Give more", &at, json!({ "tokens": most }));
                let answers = vec![answer.needs("/tokens", "Tokens altogether", more)];
                (Kind::TokensUsedUp, most.to_string(), text, at, answers)
            }
            Some(huxflux_projects::Attention::LeaderGone) => {
                let at = format!("{at}/leader");
                let answer = Answer::post("Choose a new leader", &at, json!({}));
                let answers = vec![answer.needs("/agent", "Agent", Takes::Agent {})];
                (Kind::Stuck, project.leader.to_string(), "Its leader was removed.", at, answers)
            }
            Some(huxflux_projects::Attention::GoalReached) => {
                let is_merged = project.merges.is_empty();
                let text = if is_merged { REACHED } else { REACHED_BUT_NOT_MERGED };
                let at = format!("{at}/state");
                let message = format!("/v1/agents/{}/messages", project.leader);
                let next = Answer::post("Say what comes next", message, json!({}));
                let answers = vec![
                    Answer::post("Close the project", &at, json!({ "to": "closed" })),
                    next.needs("/text", "Message", Takes::Text {}),
                ];
                let reached = project.reached_at_ms.unwrap_or_default().to_string();
                (Kind::GoalReached, reached, text, at, answers)
            }
            None => continue,
        };
        needs.push(Need {
            project: Some(id),
            asked_by: asked_by(connection, project.leader)?,
            answer_at: Some(at),
            answers,
            ..Need::new(kind, format!("{id}:{}:{about}", kind.as_str()), project.name, text)
        });
    }
    Ok(needs)
}

/// Nothing that an outside agent asked for goes on without tokens.
pub(crate) fn outside(connection: &Connection) -> Result<Vec<Need>> {
    let mut needs = Vec::new();
    for one in connections(connection)? {
        let most = one.rights.tokens;
        let used = tokens_of_connection(connection, one.id)?.new;
        if used == 0 || used < most {
            continue;
        }
        let at = format!("/v1/connections/{}", one.id);
        let content = json!({ "name": one.name, "rights": one.rights });
        let answer = Answer { method: Method::Put, ..Answer::post("Give more", &at, content) };
        let more = Takes::Number { at_least: used.max(most) + 1 };
        needs.push(Need {
            answers: vec![answer.needs("/rights/tokens", "Tokens altogether", more)],
            answer_at: Some(at),
            asked_by: Some(one.name.clone()),
            ..Need::new(
                Kind::TokensUsedUp,
                format!("{}:{}:{most}", one.id, Kind::TokensUsedUp.as_str()),
                one.name,
                "Its agents have used up the tokens that you gave it, so nothing starts.",
            )
        });
    }
    Ok(needs)
}
