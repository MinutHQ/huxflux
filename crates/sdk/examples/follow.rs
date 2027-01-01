//! Follows a chat as an app does: `follow 'huxflux://pair?…' [text]`. The link comes from `huxflux remote`, or from the
//! example hub with `--away`. It shows the newest chat, and sends it the text. Each run pairs a new app.
#![expect(clippy::print_stdout, reason = "it talks to a person")]

use std::{
    collections::HashMap,
    io::{Write, stdout},
    sync::{Arc, Mutex, PoisonError},
};

use huxflux_sdk::{Following, Hub, HubState, Keys, Problem, Result, Sdk, Update};
use serde_json::{Value, json};

/// Forgets everything at the end. An app uses the system's keychain.
#[derive(Default)]
struct Memory(Mutex<Option<Vec<u8>>>);

impl Keys for Memory {
    fn read(&self) -> Result<Option<Vec<u8>>> {
        Ok(self.0.lock().unwrap_or_else(PoisonError::into_inner).clone())
    }

    fn save(&self, secret: Vec<u8>) -> Result<()> {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(secret);
        Ok(())
    }
}

fn read(json: &str) -> Result<Value> {
    serde_json::from_str(json).map_err(|error| Problem::new("unclear_answer", error.to_string()))
}

fn text<'a>(value: &'a Value, place: &str) -> Option<&'a str> {
    value.pointer(place)?.as_str()
}

#[tokio::main]
async fn main() -> Result<()> {
    let mut words = std::env::args().skip(1);
    let link = words.next().unwrap_or_default();
    let folder = std::env::temp_dir().join(format!("huxflux-follow-{}", std::process::id()));
    let sdk = Sdk::open(folder.clone(), "Example in the terminal".into(), Arc::<Memory>::default()).await?;
    let hub = sdk.pair(link).await?;
    let shown = tokio::select! {
        shown = show(&hub, words.next()) => shown,
        problem = tell_states(&hub) => Err(problem),
        _ = tokio::signal::ctrl_c() => Ok(()),
    };
    sdk.remove(hub.id()).await?;
    drop((hub, sdk));
    tokio::fs::remove_dir_all(folder).await.ok();
    shown
}

async fn tell_states(hub: &Hub) -> Problem {
    let mut state = hub.state();
    loop {
        state = match hub.next_state(state).await {
            Ok(HubState::Connecting { problem: Some(problem) }) => {
                println!("\n[{}]", problem.message);
                HubState::Connecting { problem: Some(problem) }
            }
            Ok(state) => state,
            Err(problem) => return problem,
        };
    }
}

async fn show(hub: &Hub, message: Option<String>) -> Result<()> {
    let list = read(&hub.get("/v1/agents".into()).await?)?;
    let chats = list.get("data").and_then(Value::as_array).into_iter().flatten();
    let newest = chats.max_by_key(|chat| chat.get("active_at_ms").and_then(Value::as_i64));
    let newest = newest.ok_or_else(|| Problem::new("no_chat", "This hub has no chat yet."))?;
    let id = text(newest, "/id").unwrap_or_default();
    println!("{}\n", text(newest, "/name").unwrap_or_default());
    let following = hub.follow(format!("/v1/agents/{id}/transcript"), Vec::new());
    if let Some(message) = message {
        let body = json!({ "text": message }).to_string();
        hub.send("POST".into(), format!("/v1/agents/{id}/messages"), Some(body)).await?;
    }
    print_all(&following).await
}

/// A terminal can only add text, so this leaves out changes of what it has printed already.
async fn print_all(following: &Following) -> Result<()> {
    let mut printed: HashMap<String, usize> = HashMap::new();
    loop {
        let entries = match following.next().await? {
            Update::Whole { json, .. } => read(&json)?.as_array().cloned().unwrap_or_default(),
            Update::Changed { items, texts, .. } => {
                for more in texts {
                    *printed.entry(more.id).or_default() += more.text.len();
                    print!("{}", more.text);
                }
                items.iter().map(|item| read(item)).collect::<Result<_>>()?
            }
            Update::Refused(problem) => return Err(problem),
        };
        for entry in entries.iter().rev() {
            let (Some(id), Some(kind)) = (text(entry, "/id"), text(entry, "/kind")) else { continue };
            let said = text(entry, "/content/text").or_else(|| text(entry, "/content/title"));
            let (is_new, said) = (!printed.contains_key(id), said.unwrap_or_default());
            let before = printed.insert(id.into(), said.len()).unwrap_or_default();
            if is_new {
                print!("\n[{kind}] ");
            }
            print!("{}", said.get(before..).unwrap_or_default());
        }
        stdout().flush().ok();
    }
}
