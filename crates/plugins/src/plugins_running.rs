//! Keeps the programs of plugins as the user wants them.

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use futures_util::future::join_all;
use huxflux_kernel::{Error, FileHash, Result, Service, random};
use huxflux_store::Store;
use huxflux_tools::{AddedCall, Outside};
use serde_json::{Value, json};
use tokio::{
    sync::{
        Mutex as AsyncMutex, RwLock, RwLockReadGuard,
        broadcast::{self, error::RecvError},
        watch,
    },
    task::{JoinHandle, spawn_blocking},
    time::{Instant, sleep, timeout},
};
use tokio_util::sync::CancellationToken;

use crate::{
    commands::report_run::report_run,
    plugins_connection::{Connection, Fault},
    plugins_crashes::Crashes,
    plugins_id::PluginId,
    plugins_manifest::Manifest,
    plugins_model::{PluginCopy, Run},
    plugins_package,
    plugins_process::{Limits, Process, Start, Timing},
    plugins_queries::{Runnable, copies, runnable},
    plugins_reactions::TOPIC,
    plugins_store,
};

/// A plugin that is just starting gets this long before a request is refused.
const UNTIL_READY: Duration = Duration::from_secs(5);
/// For a tool. Agents and their harnesses wait a bit longer than this.
const TOOL_PATIENCE: Duration = Duration::from_secs(80);
/// Of what a tool answers. All of it goes into the agent's conversation.
const MAX_ANSWER: usize = 40_000;

/// Failures that nobody has read yet. More come only when something is very wrong.
const UNREAD: usize = 64;

type Ready = watch::Receiver<Option<Arc<Connection>>>;

/// A plugin that should run ended, or couldn't start.
#[derive(Clone, Debug)]
pub struct PluginFailure {
    pub plugin: PluginId,
    /// Can contain what the plugin wrote, and so secrets.
    pub problem: String,
}

/// All plugins of this hub.
#[derive(Clone)]
pub struct Plugins(Arc<Inner>);

struct Inner {
    store: Store,
    folder: PathBuf,
    limits: Arc<dyn Limits>,
    timing: Timing,
    wanted: Mutex<BTreeMap<PluginId, Wanted>>,
    /// One at a time compares what should run with what does.
    following: AsyncMutex<()>,
    /// Held while a new copy isn't in the database yet, so that nobody deletes it.
    files: RwLock<()>,
    failures: broadcast::Sender<PluginFailure>,
}

/// A plugin that should run, whether it does or not.
struct Wanted {
    revision: u64,
    ready: Ready,
    stop: CancellationToken,
    task: Option<JoinHandle<()>>,
}

/// Its files are deleted some time after this is dropped, unless it was saved.
pub struct Copied<'a> {
    pub new: PluginCopy,
    _files: RwLockReadGuard<'a, ()>,
}

impl Plugins {
    /// `folder` belongs to the plugins alone.
    pub fn new(store: Store, folder: PathBuf, limits: Arc<dyn Limits>, timing: Timing) -> Self {
        let (wanted, following, files) = Default::default();
        let failures = broadcast::Sender::new(UNREAD);
        Self(Arc::new(Inner { store, folder, limits, timing, wanted, following, files, failures }))
    }

    /// Each time from now on.
    pub fn failures(&self) -> broadcast::Receiver<PluginFailure> {
        self.0.failures.subscribe()
    }

    fn wanted(&self) -> MutexGuard<'_, BTreeMap<PluginId, Wanted>> {
        self.0.wanted.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Asks a plugin for something. Ends after `patience` at the latest.
    pub async fn request(
        &self,
        id: &PluginId,
        method: &str,
        params: Value,
        patience: Duration,
    ) -> Result<Value, Fault> {
        let mut ready = self.wanted().get(id).map(|wanted| wanted.ready.clone()).ok_or(Fault::Away)?;
        let began = Instant::now();
        let found = timeout(UNTIL_READY.min(patience), ready.wait_for(Option::is_some)).await;
        let connection =
            found.ok().and_then(Result::ok).and_then(|found| found.clone()).ok_or(Fault::Away)?;
        connection.request(method, params, patience.saturating_sub(began.elapsed())).await
    }

    /// Copies a plugin into the hub's own folder. Nothing of it runs.
    pub async fn copy(&self, from: String) -> Result<Copied<'_>> {
        let files = self.0.files.read().await;
        let copy = FileHash::of(&random::<32>()?).to_string();
        let (folder, to) = (self.0.folder.clone(), self.0.folder.join("copies").join(&copy));
        let origin = from.clone();
        let copied = spawn_blocking(move || {
            let home = folder.parent().unwrap_or(&folder);
            plugins_package::copy(&from, home, &to)
        });
        let manifest = copied.await??;
        Ok(Copied { new: PluginCopy { origin, copy, manifest }, _files: files })
    }

    /// Starts and stops programs, and deletes files that nothing uses any more.
    pub async fn follow(&self) -> Result<()> {
        let _following = self.0.following.lock().await;
        let runnable = self.0.store.read(runnable).await?;
        let ended = {
            let mut wanted = self.wanted();
            let is_same = |id: &PluginId, known: &Wanted| {
                runnable.iter().any(|now| now.id == *id && now.revision == known.revision)
            };
            let gone: Vec<_> = wanted.iter().filter(|(id, known)| !is_same(id, known)).collect();
            let gone: Vec<_> = gone.into_iter().map(|(id, _)| id.clone()).collect();
            gone.into_iter().filter_map(|id| wanted.remove(&id)).collect::<Vec<_>>()
        };
        // Never two versions at once, because they share what they saved.
        Self::end(ended).await;
        for plugin in runnable {
            let mut wanted = self.wanted();
            if !wanted.contains_key(&plugin.id) {
                let (sender, ready) = watch::channel(None);
                let (stop, id) = (CancellationToken::new(), plugin.id.clone());
                let revision = plugin.revision;
                let task = Some(tokio::spawn(self.clone().keep_running(plugin, sender, stop.clone())));
                wanted.insert(id, Wanted { revision, ready, stop, task });
            }
        }
        self.sweep().await
    }

    async fn end(ended: Vec<Wanted>) {
        for wanted in &ended {
            wanted.stop.cancel();
        }
        let tasks = join_all(ended.into_iter().filter_map(|wanted| wanted.task)).await;
        for error in tasks.into_iter().filter_map(Result::err) {
            tracing::error!("running a plugin failed: {error}");
        }
    }

    async fn sweep(&self) -> Result<()> {
        let Ok(_files) = self.0.files.try_write() else { return Ok(()) };
        let (used, folder) = (self.0.store.read(copies).await?, self.0.folder.clone());
        spawn_blocking(move || plugins_package::sweep(&folder, &used)).await?
    }

    async fn keep_running(
        self,
        plugin: Runnable,
        ready: watch::Sender<Option<Arc<Connection>>>,
        stop: CancellationToken,
    ) {
        let (mut crashes, first) = (Crashes::new(self.0.timing.failures), Instant::now());
        loop {
            let began = Instant::now();
            let starting = tokio::select! {
                () = stop.cancelled() => return,
                started = self.start(&plugin) => started,
            };
            let problem = match starting {
                Err(problem) => problem,
                Ok(mut process) => {
                    ready.send_replace(Some(Arc::clone(&process.connection)));
                    self.report(&plugin, Run::Started).await;
                    let ended = tokio::select! {
                        () = stop.cancelled() => None,
                        problem = process.ended() => Some(problem),
                    };
                    ready.send_replace(None);
                    let Some(problem) = ended else {
                        return process.stop(self.0.timing).await;
                    };
                    problem
                }
            };
            tracing::warn!(plugin = plugin.id.as_str(), "a plugin failed: {problem}");
            // Nobody has to listen.
            self.0.failures.send(PluginFailure { plugin: plugin.id.clone(), problem: problem.clone() }).ok();
            let Some(wait) = crashes.after(first.elapsed(), began.elapsed()) else {
                return self.report(&plugin, Run::GivenUp(problem)).await;
            };
            self.report(&plugin, Run::Failed(problem)).await;
            tokio::select! { () = stop.cancelled() => return, () = sleep(wait) => {} }
        }
    }

    async fn start(&self, plugin: &Runnable) -> Result<Process, String> {
        let Inner { folder, limits, timing, .. } = &*self.0;
        let data = folder.join("data").join(plugin.id.as_str());
        let made = tokio::fs::create_dir_all(&data).await;
        made.map_err(|error| format!("Its folder can't be made: {error}."))?;
        let Manifest { server, permissions, code_host, sandboxes, .. } = plugin.copy.manifest.clone();
        let start = Start {
            id: plugin.id.clone(),
            folder: folder.join("copies").join(&plugin.copy.copy),
            data,
            command: server.map(|server| server.command).unwrap_or_default(),
            permissions,
            code_host: code_host.map(|entry| entry.address),
            named: plugin.named.clone(),
            makes_sandboxes: sandboxes.is_some(),
            environment: plugin.secrets.clone(),
        };
        Process::start(limits.as_ref(), start, *timing).await
    }

    async fn report(&self, plugin: &Runnable, run: Run) {
        let (id, revision) = (plugin.id.clone(), plugin.revision);
        let saved = self.0.store.write(move |tx| report_run(tx, &id, revision, run)).await;
        if let Err(error) = saved {
            tracing::error!("saving how a plugin runs failed: {error}");
        }
    }
}

#[async_trait::async_trait]
impl Outside for Plugins {
    async fn answer(&self, call: AddedCall) -> Result<String> {
        let id = call.source.parse()?;
        let AddedCall { name, arguments, agent, .. } = call;
        let params = json!({
            "name": name, "arguments": arguments, "agent": agent.agent, "project": agent.project,
        });
        let failed = |text: String| Error::conflict("plugin_failed", text);
        let answer = self.request(&id, "tools/call", params, TOOL_PATIENCE).await;
        let answer = answer.map_err(|fault| failed(shortened(&fault.text())))?;
        let text = answer.get("text").and_then(Value::as_str);
        text.map(shortened).ok_or_else(|| failed("The plugin's answer has no text.".into()))
    }
}

fn shortened(text: &str) -> String {
    match text.char_indices().nth(MAX_ANSWER) {
        Some((end, _)) => format!("{}\n[The rest was left out.]", text.get(..end).unwrap_or_default()),
        None => text.into(),
    }
}

/// Runs the plugins while the hub does.
pub struct PluginsService(pub Plugins);

#[async_trait::async_trait]
impl Service for PluginsService {
    fn name(&self) -> &'static str {
        "plugins"
    }

    async fn run(self: Box<Self>, stop: CancellationToken) -> anyhow::Result<()> {
        let plugins = self.0;
        let mut events = plugins.0.store.subscribe();
        let reset = plugins.0.store.write(|tx| plugins_store::none_runs(tx.connection())).await;
        reset.map_err(|error| anyhow::anyhow!("{error}"))?;
        let mut is_new = true;
        while !stop.is_cancelled() {
            if is_new && let Err(error) = plugins.follow().await {
                tracing::error!("starting and stopping plugins failed: {error}");
            }
            is_new = tokio::select! {
                () = stop.cancelled() => false,
                event = events.recv() => match event {
                    Ok(event) => event.topic.starts_with(TOPIC),
                    Err(RecvError::Lagged(_)) => true,
                    Err(RecvError::Closed) => {
                        stop.cancelled().await;
                        false
                    }
                },
            };
        }
        let all = std::mem::take(&mut *plugins.wanted());
        Plugins::end(all.into_values().collect()).await;
        Ok(())
    }
}
