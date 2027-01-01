//! Where the list comes from. To add a source, write a function that reads its feature and add it to `SOURCES`.

use huxflux_access::connections;
use huxflux_agents::{
    LastTurn, TurnState, USAGE_LIMIT, agents, is_active, last_turns, open_questions, tokens_of_connection,
    waiting_secrets,
};
use huxflux_kernel::Result;
use huxflux_plugins::turned_off;
use huxflux_policy::waiting_requests;
use huxflux_projects::waiting_projects;
use huxflux_pulls::{Pull, Reason, pulls, signed_out};
use huxflux_remote::signed_out as relay_signed_out;
use huxflux_sandboxes::{Fate, Sandbox, Stage, Unknown, sandboxes, unknown_sandboxes};
use huxflux_tasks::{Attention, Filter, tasks};
use huxflux_tools::{Role, role};
use rusqlite::Connection;

use crate::{
    attention_model::{Kind, Need, asked},
    attention_queries::asked_by,
};

/// Reads what waits for the user. Every need needs a key that no other source uses.
type Source = fn(&Connection) -> Result<Vec<Need>>;

pub(crate) const SOURCES: &[Source] = &[
    approvals,
    questions,
    secrets,
    usage_limits,
    failures,
    work,
    led_work,
    outside,
    sign_ins,
    relay,
    plugins,
    sandbox_ends,
    lost_sandboxes,
    pull_requests,
];

fn approvals(connection: &Connection) -> Result<Vec<Need>> {
    let need = |request: huxflux_policy::Request| Need {
        agent: Some(request.agent),
        project: request.project,
        answer_at: Some(format!("/v1/approvals/{}/answer", request.id)),
        ..Need::new(Kind::Approval, request.id.to_string(), "", request.summary)
    };
    Ok(waiting_requests(connection)?.into_iter().map(need).collect())
}

fn questions(connection: &Connection) -> Result<Vec<Need>> {
    let mut needs = Vec::new();
    for agent in agents(connection)? {
        needs.extend(open_questions(connection, agent.id)?.into_iter().map(|question| Need {
            agent: Some(agent.id),
            answer_at: Some(format!("/v1/questions/{}/answer", question.id)),
            ..Need::new(Kind::Question, question.id.to_string(), "", asked(&question))
        }));
    }
    Ok(needs)
}

fn secrets(connection: &Connection) -> Result<Vec<Need>> {
    let need = |request: huxflux_agents::SecretRequest| Need {
        agent: Some(request.agent),
        project: request.project,
        answer_at: Some(format!("/v1/secret-requests/{}/answer", request.id)),
        ..Need::new(Kind::Secret, request.id.to_string(), "", request.wanted.summary())
    };
    Ok(waiting_secrets(connection)?.into_iter().map(need).collect())
}

fn usage_limits(connection: &Connection) -> Result<Vec<Need>> {
    let mut needs = Vec::new();
    for agent in agents(connection)? {
        // One that waits continues by itself.
        let Some(limit) = agent.usage_limit.filter(|limit| !limit.waiting) else { continue };
        let more = match limit.resets_at_ms {
            Some(_) => "Wait until it resets, or use another coding agent.",
            None => "It isn't known when it resets. Try again later, or use another coding agent.",
        };
        needs.push(Need {
            agent: Some(agent.id),
            answer_at: Some(format!("/v1/agents/{}/usage-limit", agent.id)),
            ..Need::new(
                Kind::UsageLimit,
                limit.turn.to_string(),
                "",
                format!("The usage limit of {} is reached. {more}", limit.harness),
            )
        });
    }
    Ok(needs)
}

/// The user takes care of these agents, and their last turn failed. Also those that the user dismissed.
pub(crate) fn failed(connection: &Connection) -> Result<Vec<LastTurn>> {
    let mut failed = Vec::new();
    for last in last_turns(connection)?.into_iter().filter(|last| last.state == TurnState::Failed) {
        // The user was asked about it, and has chosen.
        if last.failure.as_ref().is_some_and(|failure| failure.code == USAGE_LIMIT) {
            continue;
        }
        // In a project, the leader takes care of its workers.
        if !matches!(role(connection, last.agent)?, (Role::Worker | Role::WorkerWithTask, Some(_))) {
            failed.push(last);
        }
    }
    Ok(failed)
}

fn failures(connection: &Connection) -> Result<Vec<Need>> {
    let mut needs = Vec::new();
    for last in failed(connection)?.into_iter().filter(|last| !last.dismissed) {
        let text = last.failure.map_or_else(|| "Its turn failed.".into(), |failure| failure.message);
        needs.push(Need {
            agent: Some(last.agent),
            answer_at: Some(format!("/v1/agents/{}/messages", last.agent)),
            dismiss_at: Some(format!("/v1/turns/{}/dismiss", last.turn)),
            ..Need::new(Kind::Failed, last.turn.to_string(), "", text)
        });
    }
    Ok(needs)
}

fn work(connection: &Connection) -> Result<Vec<Need>> {
    let mut needs = Vec::new();
    for task in tasks(connection, &Filter { needs_attention: true, ..Filter::default() })? {
        let (kind, text, answer_at) = match task.needs_attention {
            Some(Attention::Blocked) => {
                let reason = task.blocked.map(|blocked| blocked.reason).unwrap_or_default();
                (Kind::Blocked, reason, "/state")
            }
            Some(Attention::Review) => (Kind::Review, "The work waits for your review.".into(), "/review"),
            Some(Attention::WorkerStopped) => {
                (Kind::Stuck, "Its worker stopped, but hasn't finished the task.".into(), "")
            }
            Some(Attention::WorkerGone) => (Kind::Stuck, "Its worker was removed.".into(), "/assign"),
            Some(Attention::NeverReady) => (Kind::Stuck, "It waits for a task that was closed.".into(), ""),
            Some(Attention::Repository) => {
                (Kind::Repository, "Choose the repository it belongs in.".into(), "")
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
            answer_at: Some(match (task.needs_attention, task.worker) {
                (Some(Attention::WorkerStopped), Some(worker)) => {
                    format!("/v1/agents/{}/messages", worker.agent)
                }
                _ => format!("/v1/tasks/{}{answer_at}", task.id),
            }),
            ..Need::new(kind, key, format!("#{} {}", task.number, task.title), text)
        });
    }
    Ok(needs)
}

const REACHED: &str = "All its tasks are done. Look at the result, then close it or say what comes next.";
const REACHED_BUT_NOT_MERGED: &str =
    "All its tasks are done, but not all work could be merged. Look at the result.";

/// What a project needs, besides its agents and tasks.
fn led_work(connection: &Connection) -> Result<Vec<Need>> {
    let mut needs = Vec::new();
    for project in waiting_projects(connection)? {
        let id = project.id;
        let (kind, about, text, answer_at) = match project.needs_attention {
            Some(huxflux_projects::Attention::Proposal) => {
                let since = project.proposed_at_ms.unwrap_or_default();
                (Kind::Proposal, since.to_string(), "Its leader waits for your answer.", "/proposal")
            }
            Some(huxflux_projects::Attention::TokensUsedUp) => {
                let most = project.tokens.unwrap_or_default();
                (Kind::TokensUsedUp, most.to_string(), "It has used up its tokens, so nothing starts.", "")
            }
            Some(huxflux_projects::Attention::LeaderGone) => {
                (Kind::Stuck, project.leader.to_string(), "Its leader was removed.", "/leader")
            }
            Some(huxflux_projects::Attention::GoalReached) => {
                let is_merged = project.merges.is_empty();
                let text = if is_merged { REACHED } else { REACHED_BUT_NOT_MERGED };
                (Kind::GoalReached, project.reached_at_ms.unwrap_or_default().to_string(), text, "/state")
            }
            None => continue,
        };
        needs.push(Need {
            project: Some(id),
            asked_by: asked_by(connection, project.leader)?,
            answer_at: Some(format!("/v1/projects/{id}{answer_at}")),
            ..Need::new(kind, format!("{id}:{}:{about}", kind.as_str()), project.name, text)
        });
    }
    Ok(needs)
}

/// Nothing that an outside agent asked for goes on without tokens.
fn outside(connection: &Connection) -> Result<Vec<Need>> {
    let mut needs = Vec::new();
    for one in connections(connection)? {
        let most = one.rights.tokens;
        let used = tokens_of_connection(connection, one.id)?.new;
        if used == 0 || used < most {
            continue;
        }
        needs.push(Need {
            answer_at: Some(format!("/v1/connections/{}", one.id)),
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

fn sign_ins(connection: &Connection) -> Result<Vec<Need>> {
    let need = |(host, problem): (String, huxflux_pulls::Trouble)| {
        Need::new(Kind::SignIn, format!("code-host:{host}"), host, problem.message)
    };
    Ok(signed_out(connection)?.into_iter().map(need).collect())
}

fn relay(connection: &Connection) -> Result<Vec<Need>> {
    let need = |relay: url::Url| Need {
        answer_at: Some("/v1/remote/sign-in".into()),
        ..Need::new(
            Kind::SignIn,
            format!("relay:{relay}"),
            relay.host_str().unwrap_or_default(),
            "Sign in to this relay. Until then, your apps can reach this hub only in its own network.",
        )
    };
    Ok(relay_signed_out(connection)?.into_iter().map(need).collect())
}

fn plugins(connection: &Connection) -> Result<Vec<Need>> {
    let need = |(id, name, problem): (huxflux_plugins::PluginId, String, String)| Need {
        answer_at: Some(format!("/v1/plugins/{id}")),
        ..Need::new(
            Kind::Stuck,
            format!("plugin:{id}"),
            name,
            format!("This plugin was turned off, because it kept failing. {problem}"),
        )
    };
    Ok(turned_off(connection)?.into_iter().map(need).collect())
}

fn sandbox_ends(connection: &Connection) -> Result<Vec<Need>> {
    let need = |one: Sandbox| {
        let ends = "This sandbox stops within ten minutes, and its agents with it. Start it again to give it more time.";
        let (key, text, answer) = match (one.stage, one.at_risk) {
            (Stage::Ending, None) => ("sandbox-ends", ends.to_owned(), "/start"),
            (Stage::Ending, Some(risk)) => ("sandbox-loses", format!("{ends} {risk}"), "/start"),
            (Stage::Usual | Stage::Over | Stage::Paused | Stage::Waking, Some(risk)) => {
                ("sandbox-risk", risk, "")
            }
            _ => return None,
        };
        let key = format!("{key}:{}:{}", one.id, one.ends_at_ms.unwrap_or_default());
        let answer_at = Some(format!("/v1/sandboxes/{}{answer}", one.id));
        Some(Need { answer_at, ..Need::new(Kind::SandboxEnds, key, one.name, text) })
    };
    Ok(sandboxes(connection)?.into_iter().filter_map(need).collect())
}

fn lost_sandboxes(connection: &Connection) -> Result<Vec<Need>> {
    let need = |one: Unknown| {
        let text = match (one.fate, one.problem) {
            (Fate::Kept, _) | (Fate::Deleted, None) => return None,
            (Fate::Deleted, Some(problem)) => format!("{problem} It may cost money until then."),
            (Fate::Undecided, _) => {
                "This hub doesn't know this sandbox, such as after it was restored from an old copy. It can hold work \
                 that is nowhere else, and may cost money. Look there first. Then delete it, or keep it."
                    .to_owned()
            }
        };
        let answer_at = Some(format!("/v1/sandboxes/{}", one.id));
        let key = format!("unknown-sandbox:{}", one.id);
        Some(Need { answer_at, ..Need::new(Kind::UnknownSandbox, key, one.kind, text) })
    };
    Ok(unknown_sandboxes(connection)?.into_iter().filter_map(need).collect())
}

fn pull_requests(connection: &Connection) -> Result<Vec<Need>> {
    let mut needs = Vec::new();
    for pull in pulls(connection)? {
        if pull.attention.is_empty() || has_worker(connection, &pull)? {
            continue;
        }
        let name = format!("{}#{}", pull.repository, pull.number);
        let text = pull.attention.iter().copied().map(reason).collect::<Vec<_>>().join(" ");
        needs.push(Need {
            pull: Some(pull.id),
            ..Need::new(Kind::PullRequest, pull.id.to_string(), name, text)
        });
    }
    Ok(needs)
}

/// News about a pull request goes to its workers.
fn has_worker(connection: &Connection, pull: &Pull) -> Result<bool> {
    for link in &pull.links {
        if is_active(connection, link.agent)? {
            return Ok(true);
        }
    }
    Ok(false)
}

const fn reason(reason: Reason) -> &'static str {
    match reason {
        Reason::Conflicts => "It has conflicts.",
        Reason::ChecksFailing => "Checks fail.",
        Reason::ChangesRequested => "A reviewer asked for changes.",
        Reason::ThreadsOpen => "Comments wait for an answer.",
        _ => "It needs someone.",
    }
}
