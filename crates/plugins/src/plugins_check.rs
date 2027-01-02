//! What every plugin must do, checked with its real program. Authors run it with `huxflux plugin check`.

use std::{path::Path, sync::Arc, time::Duration};

use futures_util::future::join_all;
use huxflux_kernel::{NotificationId, Result};
use serde_json::{Value, json};
use tokio::{task::spawn_blocking, time::Instant};

use crate::{
    plugins_connection::{Connection, Fault},
    plugins_manifest::Manifest,
    plugins_package,
    plugins_process::{Limits, Process, Start, Timing},
};

const PATIENCE: Duration = Duration::from_secs(10);

/// One thing that was checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Check {
    pub name: &'static str,
    /// What is wrong, for the author.
    pub problem: Option<String>,
}

/// Runs a plugin from its folder or archive with the limits it asks for. `place` is an empty folder for its files.
/// Nothing is asked that could change something outside. An error means that it isn't a plugin at all.
pub async fn check_plugin(from: String, place: &Path, limits: Arc<dyn Limits>) -> Result<Vec<Check>> {
    let (home, folder, data) = (place.to_owned(), place.join("copy"), place.join("data"));
    let to = folder.clone();
    let manifest = spawn_blocking(move || plugins_package::copy(&from, &home, &to)).await??;
    tokio::fs::create_dir_all(&data).await?;
    let mut checks = vec![Check { name: "plugin.toml is right", problem: None }];
    let Some(server) = &manifest.server else { return Ok(checks) };
    let secrets = manifest.permissions.secrets.iter();
    let start = Start {
        id: manifest.id.clone(),
        folder,
        data,
        command: server.command.clone(),
        permissions: manifest.permissions.clone(),
        code_host: manifest.code_host.as_ref().map(|entry| entry.address.clone()),
        named: None,
        makes_sandboxes: manifest.sandboxes.is_some(),
        environment: secrets.map(|name| (name.clone(), "only-a-test".into())).collect(),
    };
    let started = Process::start(limits.as_ref(), start, Timing::default()).await;
    let (process, problem) = match started {
        Ok(process) => (Some(process), None),
        Err(problem) => (None, Some(problem)),
    };
    checks.push(Check { name: "it starts and says who it is", problem });
    let Some(process) = process else { return Ok(checks) };

    let connection = &process.connection;
    checks.push(unknown_method(connection).await);
    checks.push(several_at_once(connection).await);
    if !manifest.tools.is_empty() {
        checks.push(unknown_tool(connection).await);
        checks.push(missing_arguments(connection, &manifest).await);
    }
    if manifest.notifications.is_some() {
        checks.push(wrong_address(connection).await);
    }
    if manifest.code_host.is_some() {
        checks.push(no_repository(connection).await);
    }
    if manifest.sandboxes.is_some() {
        checks.push(unnamed_sandbox(connection).await);
    }
    let still = ask(connection, "huxflux/still-there", json!({})).await;
    checks.push(Check {
        name: "it still answers after all of this",
        problem: matches!(still, Err(Fault::Away | Fault::Lost)).then(|| "It doesn't.".into()),
    });
    let (began, timing) = (Instant::now(), Timing::default());
    process.stop(timing).await;
    let is_late = began.elapsed() >= timing.stop;
    checks.push(Check {
        name: "it ends when its input ends",
        problem: is_late.then(|| "It had to be killed. End when there is nothing more to read.".into()),
    });
    Ok(checks)
}

async fn ask(connection: &Connection, method: &str, params: Value) -> Result<Value, Fault> {
    connection.request(method, params, PATIENCE).await
}

/// `None` if it refused with an error, as it should.
fn accepted(answer: &Result<Value, Fault>) -> Option<String> {
    match answer {
        Err(Fault::Refused { message, .. }) if message.is_empty() => Some("Its error has no message.".into()),
        Err(Fault::Refused { .. }) => None,
        Ok(answer) => Some(format!("It must answer with an error, but the result was {answer}.")),
        Err(_) => Some("It didn't answer.".into()),
    }
}

/// The hub can be newer than the plugin.
async fn unknown_method(connection: &Connection) -> Check {
    let answer = ask(connection, "huxflux/not-known", json!({})).await;
    Check { name: "it refuses a method that it doesn't know", problem: accepted(&answer) }
}

async fn several_at_once(connection: &Connection) -> Check {
    let methods: Vec<_> = (0..10).map(|n| format!("huxflux/not-known-{n}")).collect();
    let answers = join_all(methods.iter().map(|method| ask(connection, method, json!({})))).await;
    let problem = answers.iter().find_map(accepted);
    Check { name: "it answers several requests at once", problem }
}

async fn unknown_tool(connection: &Connection) -> Check {
    let call = json!({ "name": "not_a_tool", "arguments": {}, "agent": null, "project": null });
    let answer = ask(connection, "tools/call", call).await;
    Check { name: "it refuses a tool that it doesn't have", problem: accepted(&answer) }
}

/// Tools that need nothing aren't called, because they could do something.
async fn missing_arguments(connection: &Connection, manifest: &Manifest) -> Check {
    let mut problem = None;
    for tool in &manifest.tools {
        let is_picky =
            tool.input.get("required").and_then(Value::as_array).is_some_and(|list| !list.is_empty());
        if is_picky && problem.is_none() {
            let call = json!({ "name": tool.name, "arguments": {}, "agent": null, "project": null });
            let answer = ask(connection, "tools/call", call).await;
            problem = accepted(&answer).map(|problem| format!("{}: {problem}", tool.name));
        }
    }
    Check { name: "its tools refuse a call without what they need", problem }
}

/// Without an ID, so that the plugin can refuse it without asking the service.
async fn unnamed_sandbox(connection: &Connection) -> Check {
    let answer = ask(connection, "sandboxes/remove", json!({ "mark": "", "id": "" })).await;
    Check { name: "it refuses a sandbox without an ID", problem: accepted(&answer) }
}

/// Without a name, so that the plugin can refuse it without asking the host.
async fn no_repository(connection: &Connection) -> Check {
    let answer = ask(connection, "code_host/repository", json!({ "repository": "" })).await;
    Check { name: "it refuses a repository without a name", problem: accepted(&answer) }
}

async fn wrong_address(connection: &Connection) -> Check {
    let id = NotificationId::generate();
    let content =
        json!({ "action": "show", "id": id, "title": "Test", "text": "Test", "count": 1, "notices": [] });
    let notice = json!({ "id": id, "address": {}, "content": content });
    let answer = ask(connection, "notifications/send", notice).await;
    Check { name: "it refuses to notify someone without an address", problem: accepted(&answer) }
}
