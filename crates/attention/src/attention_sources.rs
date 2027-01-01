//! Where the list comes from. To add a source, write a function that reads its feature and add it to `SOURCES`.

use huxflux_access::connect_requests;
use huxflux_agents::{
    LastTurn, Seat, TurnState, USAGE_LIMIT, UsageLimit, accounts_at_limit, agents, is_active, last_turns,
    open_questions, secret_choices, waiting_secrets,
};
use huxflux_kernel::{MachineId, Result};
use huxflux_machines::{NamedAccount, accounts_of, harness_title};
use huxflux_plugins::turned_off;
use huxflux_policy::waiting_requests;
use huxflux_pulls::{Pull, Reason, pulls, signed_out};
use huxflux_remote::signed_out as relay_signed_out;
use huxflux_sandboxes::{Fate, Sandbox, Stage, Unknown, sandboxes, unknown_sandboxes};
use huxflux_store::last_event_ms;
use huxflux_tools::{Role, role};
use rusqlite::Connection;
use serde_json::{Value, json};

use crate::{
    attention_answers::{Answer, Method, to_agent, to_question, to_secret},
    attention_model::{Kind, Need, asked},
    attention_talk::{mentions, talks},
    attention_work::{led_work, outside, work},
};

/// Reads what waits for the user. Every need needs a key that no other source uses.
type Source = fn(&Connection) -> Result<Vec<Need>>;

pub(crate) const SOURCES: &[Source] = &[
    approvals,
    questions,
    mentions,
    talks,
    connecting,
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
    let need = |request: huxflux_policy::Request| {
        let at = format!("/v1/approvals/{}/answer", request.id);
        let answer = |label: &str, answer: &str| Answer::post(label, &at, json!({ "answer": answer }));
        Need {
            agent: Some(request.agent),
            project: request.project,
            answers: vec![answer("Allow", "approve"), answer("Decline", "decline")],
            answer_at: Some(at),
            ..Need::new(Kind::Approval, request.id.to_string(), "", request.summary)
        }
    };
    Ok(waiting_requests(connection)?.into_iter().map(need).collect())
}

fn questions(connection: &Connection) -> Result<Vec<Need>> {
    let mut needs = Vec::new();
    for agent in agents(connection)? {
        needs.extend(open_questions(connection, agent.id)?.into_iter().map(|question| {
            let at = format!("/v1/questions/{}/answer", question.id);
            Need {
                agent: Some(agent.id),
                answers: to_question(&at, &question.content),
                answer_at: Some(at),
                ..Need::new(Kind::Question, question.id.to_string(), "", asked(&question))
            }
        }));
    }
    Ok(needs)
}

/// Only declining is complete here, because the user has to choose rights to allow it.
fn connecting(connection: &Connection) -> Result<Vec<Need>> {
    let need = |request: huxflux_access::ConnectRequest| {
        let at = format!("/v1/connect-requests/{}", request.id);
        let who = match &request.address {
            Some(address) => format!("It is at home at {address}."),
            None => format!("Nobody has checked who it is. It is at {}.", request.returns_to),
        };
        let text = format!(
            "Wants to start chats and work here. {who} Allow it only if you see its code in your browser."
        );
        Need {
            answers: vec![Answer::post("Decline", format!("{at}/decline"), json!({}))],
            answer_at: Some(format!("{at}/allow")),
            ..Need::new(Kind::Connect, request.id.to_string(), request.name, text)
        }
    };
    Ok(connect_requests(connection)?.into_iter().map(need).collect())
}

fn secrets(connection: &Connection) -> Result<Vec<Need>> {
    let need = |request: huxflux_agents::SecretRequest| {
        let at = format!("/v1/secret-requests/{}/answer", request.id);
        Ok(Need {
            agent: Some(request.agent),
            project: request.project,
            answers: to_secret(&at, &secret_choices(connection, &request)?, &request.wanted),
            answer_at: Some(at),
            ..Need::new(Kind::Secret, request.id.to_string(), "", request.wanted.summary())
        })
    };
    waiting_secrets(connection)?.into_iter().map(need).collect()
}

fn usage_limits(connection: &Connection) -> Result<Vec<Need>> {
    let mut needs = Vec::new();
    for agent in agents(connection)? {
        // One that waits continues by itself.
        let Some(limit) = agent.usage_limit.filter(|limit| !limit.waiting) else { continue };
        let others = other_accounts(connection, agent.machine, &limit)?;
        let other =
            if others.is_empty() { "another coding agent" } else { "another account or coding agent" };
        let more = match limit.resets_at_ms {
            Some(_) => format!("Wait until it resets, or use {other}."),
            None => format!("It isn't known when it resets. Try again later, or use {other}."),
        };
        let at = format!("/v1/agents/{}/usage-limit", agent.id);
        let wait = Answer::post("Wait", &at, json!({ "choice": "wait" }));
        let again = Answer::post("Try now", &at, json!({ "choice": "try_now" }));
        let switch = others.iter().map(|one| {
            let body = json!({ "harness": one.harness, "account": one.account });
            let at = format!("/v1/agents/{}/harness", agent.id);
            Answer::post(format!("Continue with {}", one.name), at, body)
        });
        needs.push(Need {
            agent: Some(agent.id),
            answers: limit.resets_at_ms.map(|_| wait).into_iter().chain(switch).chain([again]).collect(),
            answer_at: Some(at),
            ..Need::new(
                Kind::UsageLimit,
                limit.turn.to_string(),
                "",
                format!(
                    "The usage limit of {} is reached. {more}",
                    limited(connection, agent.machine, &limit)?
                ),
            )
        });
    }
    Ok(needs)
}

/// The accounts of the same coding agent that can go on. What they have left isn't always known.
fn other_accounts(
    connection: &Connection,
    machine: MachineId,
    limit: &UsageLimit,
) -> Result<Vec<NamedAccount>> {
    let held = accounts_at_limit(connection, machine, last_event_ms(connection)?)?;
    let mut all = accounts_of(connection, machine, &limit.harness)?;
    all.retain(|one| {
        let seat = Seat { harness: one.harness.clone(), account: one.account };
        one.account != limit.account && !held.contains_key(&seat)
    });
    Ok(all)
}

/// With the name of the account if there are more.
fn limited(connection: &Connection, machine: MachineId, limit: &UsageLimit) -> Result<String> {
    let title = harness_title(connection, &limit.harness)?;
    let all = accounts_of(connection, machine, &limit.harness)?;
    let own = all.iter().find(|one| one.account == limit.account).filter(|_| all.len() > 1);
    Ok(own.map_or_else(|| title.clone(), |own| format!("{title} with the account {}", own.name)))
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
        let at = format!("/v1/agents/{}/messages", last.agent);
        let dismiss_at = format!("/v1/turns/{}/dismiss", last.turn);
        let mut answers = to_agent(&at);
        answers.push(Answer::post("Leave it", &dismiss_at, json!({})));
        needs.push(Need {
            agent: Some(last.agent),
            answers,
            answer_at: Some(at),
            dismiss_at: Some(dismiss_at),
            ..Need::new(Kind::Failed, last.turn.to_string(), "", text)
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
    let at = "/v1/remote/sign-in";
    let need = |relay: url::Url| Need {
        answers: vec![Answer { body: None, opens_page: true, ..Answer::post("Sign in", at, Value::Null) }],
        answer_at: Some(at.into()),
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
        answers: vec![Answer::post("Turn it on again", format!("/v1/plugins/{id}"), json!({ "on": true }))],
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
        let at = format!("/v1/sandboxes/{}{answer}", one.id);
        // Work at risk can need anything, so the user looks at the sandbox first.
        let more = (one.stage == Stage::Ending).then(|| Answer::post("Give it more time", &at, json!({})));
        Some(Need {
            answers: more.into_iter().collect(),
            answer_at: Some(at),
            ..Need::new(Kind::SandboxEnds, key, one.name, text)
        })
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
        let at = format!("/v1/sandboxes/{}", one.id);
        let delete = Answer::post("Delete it", format!("{at}?discard_work=true"), Value::Null);
        let answers = vec![
            Answer::post("Keep it", format!("{at}/keep"), json!({})),
            Answer { method: Method::Delete, body: None, destroys: true, ..delete },
        ];
        let key = format!("unknown-sandbox:{}", one.id);
        let title = format!("Unknown sandbox ({})", one.kind);
        Some(Need { answers, answer_at: Some(at), ..Need::new(Kind::UnknownSandbox, key, title, text) })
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
