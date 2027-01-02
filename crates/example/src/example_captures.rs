//! Answers of the API, kept as example data.

use anyhow::Context;
use huxflux_testkit::Client;
use serde_json::{Value, json};

/// What an app loads for its lists.
const LISTS: [(&str, &str); 9] = [
    ("agents", "/v1/agents"),
    ("needs-you", "/v1/needs-you"),
    ("projects", "/v1/projects"),
    ("tasks", "/v1/tasks"),
    ("pulls", "/v1/pulls"),
    ("repositories", "/v1/repositories"),
    ("workspaces", "/v1/workspaces"),
    ("machines", "/v1/machines"),
    ("sandboxes", "/v1/sandboxes"),
];
/// Of one chat.
const CHAT: [(&str, &str); 8] = [
    ("agent", ""),
    ("transcript", "/transcript?limit=200"),
    ("pins", "/pins"),
    ("questions", "/questions"),
    ("queue", "/queue"),
    ("settings", "/settings"),
    ("commands", "/commands"),
    ("usage", "/usage"),
];

pub(crate) struct Capture {
    pub(crate) file: String,
    pub(crate) path: String,
    pub(crate) answer: Value,
}

#[derive(Default)]
pub(crate) struct Captures(pub(crate) Vec<Capture>);

impl Captures {
    /// `save file path`, `save-page file agent`, `save-lists folder`, `save-chat folder agent` or `save-project folder
    /// project`.
    pub(crate) async fn take(&mut self, client: &Client, what: &str, rest: &str) -> anyhow::Result<()> {
        let mut words = rest.split(' ');
        let (to, about) = (words.next().unwrap_or_default(), words.next().unwrap_or_default());
        match what {
            "save-lists" => {
                for (name, path) in LISTS {
                    self.save(client, format!("{to}/{name}"), path.into()).await?;
                }
            }
            "save-chat" => {
                let of = format!("/v1/agents/{about}");
                for (name, path) in CHAT {
                    self.save(client, format!("{to}/{name}"), format!("{of}{path}")).await?;
                }
                let (_, agent) = client.get(&of).await;
                let workspace = agent["workspace"].as_str().context("it has no workspace")?;
                let path = format!("/v1/workspaces/{workspace}");
                self.save(client, format!("{to}/workspace"), path.clone()).await?;
                self.save(client, format!("{to}/changes"), format!("{path}/changes")).await?;
                self.save(client, format!("{to}/pulls"), format!("/v1/pulls?agent={about}")).await?;
            }
            // What an app loads when the user scrolls up.
            "save-page" => {
                let path = format!("/v1/agents/{about}/transcript?limit=200");
                let (_, newest) = client.get(&path).await;
                let oldest = newest.as_array().and_then(|all| all.last()).context("it is empty")?;
                let before = &oldest["position"];
                self.save(client, to.into(), format!("{path}&before={before}")).await?;
            }
            "save-project" => {
                let of = format!("/v1/projects/{about}");
                self.save(client, format!("{to}/project"), of.clone()).await?;
                self.save(client, format!("{to}/usage"), format!("{of}/usage")).await?;
                self.save(client, format!("{to}/tasks"), format!("/v1/tasks?project={about}")).await?;
                self.save(client, format!("{to}/pulls"), format!("/v1/pulls?project={about}")).await?;
            }
            _ => self.save(client, to.into(), about.into()).await?,
        }
        Ok(())
    }

    async fn save(&mut self, client: &Client, file: String, path: String) -> anyhow::Result<()> {
        let (status, answer) = client.send(reqwest::Method::GET, &path, &Value::Null).await;
        anyhow::ensure!(status.is_success() || path.contains("/workspaces/"), "{path}: {status} {answer}");
        if status.is_success() {
            self.0.push(Capture { file: format!("{file}.json"), path, answer });
        }
        Ok(())
    }

    /// Which request each file answers.
    pub(crate) fn index(&self) -> Value {
        self.0.iter().map(|one| json!({ "file": one.file, "get": one.path })).collect()
    }
}
