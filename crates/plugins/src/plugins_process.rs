//! One run of a plugin's program.

use std::{any::Any, collections::BTreeMap, path::PathBuf, process::Stdio, sync::Arc, time::Duration};

use huxflux_kernel::{Error, Result};
use huxflux_protocol::Host;
use serde_json::json;
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::{Child, Command},
    task::JoinHandle,
    time::timeout,
};

use crate::{
    plugins_code_host::HostAddress,
    plugins_connection::{Connection, Fault},
    plugins_id::PluginId,
    plugins_manifest::{PROTOCOL, Permissions},
};

/// Of what it wrote about its problems, to show to the user.
const LAST_WORDS: usize = 1000;

/// A program to start with limits.
#[derive(Clone, Debug)]
pub struct Start {
    pub id: PluginId,
    /// Its own files, which it can only read. It starts there.
    pub folder: PathBuf,
    /// The only place where it can always write.
    pub data: PathBuf,
    pub command: Vec<String>,
    pub permissions: Permissions,
    /// It can reach this too.
    pub code_host: Option<HostAddress>,
    /// A place that the user named, so it can be in their own network.
    pub named: Option<Host>,
    /// It puts the runner's own programs into sandboxes, so it can read those.
    pub makes_sandboxes: bool,
    pub environment: BTreeMap<String, String>,
}

/// Ready to start, with its limits.
pub struct Limited {
    pub program: PathBuf,
    pub arguments: Vec<String>,
    /// All of it.
    pub environment: BTreeMap<String, String>,
    /// Kept until the program has ended.
    pub keep: Box<dyn Any + Send>,
}

/// What keeps plugins to what the user approved. The program gives it to the hub, because it depends on the computer.
#[async_trait::async_trait]
pub trait Limits: Send + Sync + 'static {
    /// An error if a limit can't be held. The plugin then doesn't start.
    async fn limit(&self, start: Start) -> Result<Limited>;
}

/// For a hub that can't run plugins.
#[derive(Clone, Copy, Debug)]
pub struct NoLimits;

#[async_trait::async_trait]
impl Limits for NoLimits {
    async fn limit(&self, _: Start) -> Result<Limited> {
        Err(Error::conflict("limits_unavailable", "This hub has no way to limit what a plugin reaches."))
    }
}

/// How patient the hub is with a plugin.
#[derive(Clone, Copy, Debug)]
pub struct Timing {
    pub start: Duration,
    pub stop: Duration,
    /// More than this within ten minutes turn it off.
    pub failures: usize,
}

impl Default for Timing {
    fn default() -> Self {
        Self { start: Duration::from_secs(20), stop: Duration::from_secs(3), failures: 10 }
    }
}

pub(crate) struct Process {
    pub(crate) connection: Arc<Connection>,
    child: Child,
    reading: JoinHandle<String>,
    problems: JoinHandle<String>,
    _keep: Box<dyn Any + Send>,
}

impl Process {
    /// Returns once the plugin has said that it is ready. An error is for the user.
    pub(crate) async fn start(limits: &dyn Limits, start: Start, timing: Timing) -> Result<Self, String> {
        let code_host = start.code_host.as_ref().map(|address| json!({ "address": address }));
        let about =
            json!({ "protocol": PROTOCOL, "id": start.id, "data": start.data, "code_host": code_host });
        let (id, folder) = (start.id.clone(), start.folder.clone());
        let limited = limits.limit(start).await.map_err(|error| error.message().to_owned())?;
        let mut child = Command::new(&limited.program)
            .args(&limited.arguments)
            .env_clear()
            .envs(&limited.environment)
            .current_dir(folder)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|error| format!("{} can't be started: {error}.", limited.program.display()))?;
        let (Some(input), Some(output), Some(errors)) =
            (child.stdin.take(), child.stdout.take(), child.stderr.take())
        else {
            return Err("Its input and output are missing.".into());
        };
        let (connection, lines) = Connection::new();
        let connection = Arc::new(connection);
        let (writer, reader) = (Arc::clone(&connection), Arc::clone(&connection));
        // Fails when the program is gone, which the reader notices too.
        tokio::spawn(async move { writer.write(lines, input).await.ok() });
        let reading = tokio::spawn(async move { reader.read(output).await });
        let problems = tokio::spawn(last_words(errors));
        let mut process = Self { connection, child, reading, problems, _keep: limited.keep };

        let answer = process.connection.request("initialize", about, timing.start).await;
        let why = match answer {
            Ok(answer) if answer.get("protocol") != Some(&json!(PROTOCOL)) => {
                format!("It must answer \"initialize\" with \"protocol\": {PROTOCOL}.")
            }
            Ok(answer) if answer.get("id") != Some(&json!(id)) => {
                format!("It says that it is {}, not {id}.", answer.get("id").unwrap_or_default())
            }
            Ok(_) => return Ok(process),
            Err(Fault::Refused { message, .. }) => format!("It can't start: {message}"),
            Err(_) => "It didn't say that it is ready.".into(),
        };
        // It would otherwise go on until someone stops it.
        process.child.start_kill().ok();
        let ended = process.ended().await;
        Err(if ended.contains('\n') { format!("{why} {ended}") } else { why })
    }

    /// Waits until it has ended or can't go on, and returns why.
    pub(crate) async fn ended(&mut self) -> String {
        let mut why = match (&mut self.reading).await {
            Ok(why) => why,
            Err(error) => format!("Reading its output failed: {error}."),
        };
        // It may have closed only its output.
        if let Ok(Ok(status)) = timeout(Duration::from_millis(500), self.child.wait()).await {
            why = format!("{why} ({status})");
        }
        self.child.start_kill().ok();
        self.child.wait().await.ok();
        // Something it started can still have this open.
        let words = timeout(Duration::from_millis(500), &mut self.problems).await;
        match words {
            Ok(Ok(words)) if !words.is_empty() => format!("{why} It wrote:\n{words}"),
            _ => why,
        }
    }

    /// Closes its input and gives it a moment to finish.
    pub(crate) async fn stop(mut self, timing: Timing) {
        self.connection.close();
        if timeout(timing.stop, self.child.wait()).await.is_err() {
            self.child.start_kill().ok();
            self.child.wait().await.ok();
        }
        self.reading.abort();
        self.problems.abort();
    }
}

/// Reads all of it, so that the program never waits, but keeps only the end.
async fn last_words(mut errors: impl AsyncRead + Unpin) -> String {
    let (mut kept, mut part) = (Vec::new(), [0; 4096]);
    while let Ok(length @ 1..) = errors.read(&mut part).await {
        kept.extend(part.iter().take(length));
        let extra = kept.len().saturating_sub(LAST_WORDS);
        kept.drain(..extra);
    }
    String::from_utf8_lossy(&kept).trim().to_owned()
}
