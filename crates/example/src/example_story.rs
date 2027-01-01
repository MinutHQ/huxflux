//! Plays a story on the hub: everything that the user does in it, over the API.

use std::{collections::BTreeMap, fs, io, path::PathBuf, time::Duration};

use anyhow::{Context, bail};
use huxflux_links::EXTENSION;
use huxflux_pulls::Details;
use huxflux_testkit::{Client, Events};
use reqwest::Method;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::time::sleep;

use crate::{
    example_captures::Captures,
    example_events::Heard,
    example_hub::{Example, pace},
    example_repositories,
};

/// The newest event, how many agents wait for the story, and how often the hub has asked the code hosts since the step before.
pub(crate) type Settled = (u64, usize, u64);

const CHANGED: &str = "The hub does something else now. Record the example data again, as its README says.";

pub(crate) struct Story<'a> {
    example: &'a Example,
    pub(crate) heard: Heard,
    /// What was made, by the name that the story gives it.
    names: BTreeMap<String, String>,
    /// What happened after each step the last time. Empty if nobody knows.
    expected: Vec<Settled>,
    /// The same for this time.
    pub(crate) settled: Vec<Settled>,
    pub(crate) captures: Captures,
    /// The events between these belong to the example data.
    pub(crate) recorded: (u64, u64),
    /// Follows the changed files of one workspace.
    shown: Option<Events>,
}

impl<'a> Story<'a> {
    pub(crate) async fn new(example: &'a Example, expected: Vec<Settled>) -> Self {
        let names =
            [("machine", example.machine.clone()), ("folder", example.folder.to_string_lossy().into_owned())];
        Self {
            example,
            heard: Heard::follow(&example.client).await,
            names: names.map(|(name, value)| (name.into(), value)).into(),
            expected,
            settled: Vec::new(),
            captures: Captures::default(),
            recorded: (0, 0),
            shown: None,
        }
    }

    /// Each line is a step. One that starts with spaces belongs to the line before.
    pub(crate) async fn tell(&mut self, text: &str) -> anyhow::Result<()> {
        fs::create_dir_all(pace(&self.example.folder))?;
        self.settle().await?;
        let text = text.replace("\n  ", " ");
        for step in text.lines().filter(|line| !line.is_empty() && !line.starts_with('#')) {
            let step = self.named(step);
            self.step(&step).await.with_context(|| step.clone())?;
            self.settle().await.with_context(|| step.clone())?;
        }
        Ok(())
    }

    /// Waits for everything that follows from a step, one agent after the other.
    async fn settle(&mut self) -> anyhow::Result<()> {
        loop {
            let expected = self.expected.get(self.settled.len()).copied();
            let came = self.heard.settle(expected.map(|(seq, ..)| seq)).await;
            let waiting = self.waiting(expected.map_or(0, |(_, waiting, _)| waiting)).await?;
            let asked = self.asked(expected.map_or(0, |(.., asked)| asked)).await;
            let now = (self.heard.newest(), waiting.len(), asked);
            if !came || expected.is_some_and(|(seq, waiting, _)| (seq, waiting) != (now.0, now.1)) {
                bail!("{CHANGED} Expected {expected:?}, but this came: {now:?}\n{}", self.heard.last());
            }
            self.settled.push(now);
            let Some(first) = waiting.first() else { return Ok(()) };
            fs::remove_file(first)?;
        }
    }

    /// Most answers of a code host change nothing, so no event tells about them. Without waiting for them, the hub
    /// could ask for two things at once the next time, or not.
    async fn asked(&self, expected: u64) -> u64 {
        let before: u64 = self.settled.iter().map(|(.., asked)| asked).sum();
        for _ in 0..100 {
            if self.example.hosts.asked() >= before + expected {
                // The answer is still being saved.
                sleep(Duration::from_millis(if expected > 0 { 10 } else { 0 })).await;
                break;
            }
            sleep(Duration::from_millis(3)).await;
        }
        self.example.hosts.asked() - before
    }

    /// Where agents wait, the oldest agent first. They may still be on the way there.
    async fn waiting(&self, expected: usize) -> anyhow::Result<Vec<PathBuf>> {
        for _ in 0..500 {
            let files = fs::read_dir(pace(&self.example.folder))?;
            let mut waiting = files.map(|file| Ok(file?.path())).collect::<io::Result<Vec<_>>>()?;
            if waiting.len() >= expected {
                waiting.sort();
                return Ok(waiting);
            }
            sleep(Duration::from_millis(2)).await;
        }
        bail!("{CHANGED} An agent doesn't get to the same place any more.")
    }

    fn named(&self, text: &str) -> String {
        let fill =
            |text: String, (name, value): (&String, &String)| text.replace(&format!("{{{name}}}"), value);
        self.names.iter().fold(text.to_owned(), fill)
    }

    async fn step(&mut self, step: &str) -> anyhow::Result<()> {
        let (what, rest) = step.split_once(' ').unwrap_or((step, ""));
        match what {
            "seconds" => self.example.clock.advance(Duration::from_secs(rest.parse()?)),
            "minutes" => self.example.clock.advance(Duration::from_mins(rest.parse()?)),
            "post" | "put" => self.request_named(what, rest).await?,
            "repository" => self.repository(rest).await?,
            "chat" => self.chat(rest).await?,
            "say" => {
                let (agent, text) = split(rest)?;
                let path = format!("/v1/agents/{}/messages", self.id(agent)?);
                self.post(&path, &json!({ "text": text })).await?;
            }
            "link" => self.link(rest).await?,
            "outside" => self.outside(rest).await?,
            "read" => {
                let path = format!("/v1/agents/{}/read", self.id(rest)?);
                self.post(&path, &json!({ "to": self.heard.newest() })).await?;
            }
            "upload" => self.upload(rest).await?,
            "send" => self.send_with_file(rest).await?,
            "answer" => self.answer(rest).await?,
            "pull" => self.pull(rest)?,
            "refresh" => {
                let path = format!("/v1/pulls/{}/refresh", self.id(rest)?);
                self.post(&path, &Value::Null).await?;
            }
            "workspace" => {
                let (name, agent) = split(rest)?;
                let workspace = self.workspace(agent).await?;
                self.names.insert(name.into(), workspace);
            }
            "machine" => {
                self.example.client.pair_machine(rest).await;
            }
            "signal" => fs::write(self.example.folder.join(rest), "")?,
            "find" => self.find(rest).await?,
            "record" => self.recorded.0 = self.heard.newest(),
            "end-record" => self.recorded.1 = self.heard.newest(),
            "show" => self.show(rest).await?,
            "save" | "save-lists" | "save-page" | "save-chat" | "save-project" => {
                self.captures.take(&self.example.client, what, rest).await?;
            }
            _ => bail!("the story has no step called {what}"),
        }
        Ok(())
    }

    fn id(&self, name: &str) -> anyhow::Result<String> {
        self.names.get(name).cloned().with_context(|| format!("nothing is called {name}"))
    }

    async fn post(&self, path: &str, content: &Value) -> anyhow::Result<Value> {
        self.request(Method::POST, path, content).await
    }

    async fn request(&self, method: Method, path: &str, content: &Value) -> anyhow::Result<Value> {
        let (status, reply) = self.example.client.send(method, path, content).await;
        anyhow::ensure!(status.is_success(), "{path}: {status} {reply}");
        Ok(reply)
    }

    /// `post name=/v1/… {…}`. The name is for the ID in the answer, and can be missing.
    async fn request_named(&mut self, method: &str, rest: &str) -> anyhow::Result<()> {
        let (target, content) = rest.split_once(' ').unwrap_or((rest, "null"));
        let (name, path) = target.split_once('=').unwrap_or(("", target));
        let method = if method == "put" { Method::PUT } else { Method::POST };
        let reply = self.request(method, path, &serde_json::from_str(content)?).await?;
        self.name(name, &reply);
        Ok(())
    }

    fn name(&mut self, name: &str, reply: &Value) {
        if let Some(id) = reply.get("id").and_then(Value::as_str).filter(|_| !name.is_empty()) {
            self.names.insert(name.into(), id.into());
        }
        if let Some(key) = reply.get("key").and_then(Value::as_str).filter(|_| !name.is_empty()) {
            self.names.insert(format!("{name}-key"), key.into());
        }
    }

    /// Its name, and its address if it isn't at the usual code host.
    async fn repository(&mut self, rest: &str) -> anyhow::Result<()> {
        let (name, url) = match rest.split_once(' ') {
            Some((name, url)) => (name, url.to_owned()),
            None => (rest, format!("https://code.example/lantern/{rest}")),
        };
        let folder = example_repositories::make(&self.example.folder, name)?;
        let made = self.post("/v1/repositories", &json!({ "name": name, "url": url })).await?;
        self.name(name, &made);
        let place = json!({ "machine": self.example.machine, "folder": folder });
        self.post(&format!("/v1/repositories/{}/folder", self.id(name)?), &place).await?;
        Ok(())
    }

    /// `chat name repository Title | message`. Without a repository, it is `-`.
    async fn chat(&mut self, rest: &str) -> anyhow::Result<()> {
        let (name, rest) = split(rest)?;
        let (repository, rest) = split(rest)?;
        let (title, message) = rest.split_once(" | ").unwrap_or((rest, ""));
        let mut new = json!({ "name": title, "harness": "scripted", "machine": self.example.machine });
        if let Some(new) = new.as_object_mut() {
            if repository != "-" {
                new.insert("repository".into(), self.id(repository)?.into());
            }
            if !message.is_empty() {
                new.insert("message".into(), json!({ "text": message }));
            }
        }
        let made = self.post("/v1/agents", &new).await?;
        self.name(name, &made);
        Ok(())
    }

    /// `link planner {…}` signs in to the other system, and lets its bot with this ID in with these rights.
    async fn link(&mut self, rest: &str) -> anyhow::Result<()> {
        let (bot, rights) = split(rest)?;
        let other = &self.example.other;
        let new = json!({ "url": other.url, "redirect_uri": "http://127.0.0.1:4242/links" });
        let started = self.post("/v1/links/sign-in", &new).await?;
        let back = other.sign_in(started["address"].as_str().context("nowhere to sign in")?).await;
        let proposal = self.post("/v1/links/sign-in/finish", &json!({ "address": back })).await?;
        let rights: Value = serde_json::from_str(rights)?;
        let people = json!([{ "id": "kim", "name": "Kim" }]);
        let writers = json!({ "kind": "people", "people": people });
        let choice = json!({ "code": bot, "rights": rights, "writers": writers });
        let link = json!({ "proposal": proposal["id"], "bots": [choice] });
        let link = self.post("/v1/links", &link).await?;
        let (_, all) = self.example.client.get("/v1/links").await;
        let one = all.as_array().into_iter().flatten().find(|one| one["id"] == link["id"]);
        let id = one.and_then(|one| one["bots"][0].as_str()).context("it has no bot")?;
        self.names.insert(bot.into(), id.into());
        Ok(())
    }

    /// `outside helper name message`, over A2A with the key of `helper`. The chat has the name, or gets it now.
    /// A bot of a link also says who writes: `outside planner/kim name message`. `@you` at the start tags the user.
    async fn outside(&mut self, rest: &str) -> anyhow::Result<()> {
        let (connection, rest) = split(rest)?;
        let (chat, text) = split(rest)?;
        let (key, from) = match connection.split_once('/') {
            Some((bot, person)) => {
                let key = self.example.other.key(bot).context("it isn't linked")?;
                let name = person[..1].to_uppercase() + &person[1..];
                let from = json!({ "kind": "person", "id": person, "name": name });
                let tags = if text.starts_with("@you") { json!([{ "kind": "user" }]) } else { json!([]) };
                (key, json!({ EXTENSION: { "from": from, "tags": tags } }))
            }
            None => (self.id(&format!("{connection}-key"))?, json!({})),
        };
        let client = Client::new(self.example.client.url(), Some(key));
        let mut message = json!({
            "messageId": self.settled.len().to_string(), "role": "ROLE_USER", "parts": [{ "text": text }],
            "metadata": from,
        });
        if let Some((known, message)) = self.names.get(chat).zip(message.as_object_mut()) {
            message.insert("contextId".into(), known.as_str().into());
        }
        let content = json!({ "message": message, "configuration": { "returnImmediately": true } });
        let request = client.request(Method::POST, "/a2a/message:send").header("a2a-version", "1.0");
        let reply: Value = request.json(&content).send().await?.error_for_status()?.json().await?;
        let known = reply["task"]["contextId"].as_str().context("it has no chat")?;
        self.names.insert(chat.into(), known.into());
        Ok(())
    }

    /// A file of the story, which then has its name.
    async fn upload(&mut self, name: &str) -> anyhow::Result<()> {
        let content = fs::read(self.example.folder.join("story").join(name))?;
        let hash = format!("{:x}", Sha256::digest(&content));
        let new = json!({ "files": [{ "hash": hash, "size": content.len() }] });
        self.post("/v1/uploads", &new).await?;
        let request = self.example.client.request(Method::PUT, &format!("/v1/uploads/{hash}"));
        request.body(content).send().await?.error_for_status()?;
        self.names.insert(name.into(), hash);
        Ok(())
    }

    /// `send agent message | file`, for a file that was uploaded.
    async fn send_with_file(&self, rest: &str) -> anyhow::Result<()> {
        let (agent, rest) = split(rest)?;
        let (text, file) = rest.split_once(" | ").context("there is no file")?;
        let content = json!({ "text": text, "files": [{ "name": file, "hash": self.id(file)? }] });
        self.post(&format!("/v1/agents/{}/messages", self.id(agent)?), &content).await?;
        Ok(())
    }

    /// Answers what this agent asks, where "Needs you" says.
    async fn answer(&self, rest: &str) -> anyhow::Result<()> {
        let (name, content) = split(rest)?;
        let (_, needs) = self.example.client.get("/v1/needs-you").await;
        let id = self.id(name)?;
        let need = needs.as_array().into_iter().flatten().find(|need| need["agent"] == id.as_str());
        let path = need.and_then(|need| need["answer_at"].as_str()).context("it asks nothing")?;
        self.post(path, &serde_json::from_str(content)?).await?;
        Ok(())
    }

    /// `pull repository {…}`, as the code host has it.
    fn pull(&self, rest: &str) -> anyhow::Result<()> {
        let (repository, content) = split(rest)?;
        let details: Details = serde_json::from_value(crate::example_pulls::complete(
            repository,
            &serde_json::from_str(content)?,
            self.example.clock.now().as_millisecond(),
        ))?;
        self.example.hosts.code.put(&format!("lantern/{repository}"), details);
        Ok(())
    }

    /// `find name /v1/… field value` names the first in a list with this value, such as what an agent made.
    async fn find(&mut self, rest: &str) -> anyhow::Result<()> {
        let (name, rest) = split(rest)?;
        let (path, rest) = split(rest)?;
        let (field, value) = split(rest)?;
        let (_, all) = self.example.client.get(path).await;
        let found = all.as_array().into_iter().flatten().find(|one| {
            one.pointer(field).is_some_and(|found| {
                found.as_str() == Some(value)
                    || serde_json::from_str(value).is_ok_and(|value: Value| value == *found)
            })
        });
        let id = found.and_then(|one| one["id"].as_str()).with_context(|| format!("not in {all}"))?;
        self.names.insert(name.into(), id.to_owned());
        Ok(())
    }

    async fn workspace(&self, agent: &str) -> anyhow::Result<String> {
        let (_, agent) = self.example.client.get(&format!("/v1/agents/{}", self.id(agent)?)).await;
        Ok(agent["workspace"].as_str().context("it has no workspace")?.to_owned())
    }

    async fn show(&mut self, agent: &str) -> anyhow::Result<()> {
        self.shown = None;
        if !agent.is_empty() {
            let workspace = self.workspace(agent).await?;
            self.shown = Some(self.example.client.follow(&format!("?show={workspace}&topics=none")).await);
        }
        Ok(())
    }
}

fn split(text: &str) -> anyhow::Result<(&str, &str)> {
    text.split_once(' ').with_context(|| format!("something is missing after {text}"))
}
