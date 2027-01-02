//! An agent's program: how it starts, with which settings and with which tools.

use std::{collections::BTreeMap, future::pending, path::PathBuf, pin::pin, sync::Arc, time::Duration};

use huxflux_harness::{Harness, Message, Output, Session, Start, ToolServer, ToolsAs};
use huxflux_kernel::{Account, Error, Result, command_word};
use huxflux_protocol::{Input, Limits, RunsIn, StartTurn};
use huxflux_sandbox::Ready;
use serde_json::Value;
use tokio::{fs, sync::mpsc};

use crate::{
    runner_commands::Tools,
    runner_credentials::readable,
    runner_files::files_folder,
    runner_hux::{HINT, Socket},
    runner_limits::{Spot, replaced},
    runner_pages::{Browser, browser},
    runner_processes::Started,
    runner_starters::{Starter, Who},
    runner_tools::tool_server,
    runner_usage::is_usage,
};

/// A program that is running.
pub(crate) struct Program {
    pub(crate) harness: String,
    pub(crate) account: Account,
    pub(crate) folder: String,
    pub(crate) session: Arc<Session>,
    pub(crate) outputs: mpsc::Receiver<Output>,
    settings: BTreeMap<String, Value>,
    tools: Vec<String>,
    /// Something the user should know about this program.
    pub(crate) notice: Option<String>,
    /// Between turns, and still to be read: titles and usage.
    pub(crate) heard: Vec<Output>,
    /// The conversation began in this program.
    pub(crate) from_start: bool,
    /// Open while the agent uses its tools as commands. Its browser ends with it.
    _commands: Option<Socket>,
    /// What to tell the agent about them, until it was told.
    hint: Option<&'static str>,
    limits: Limits,
    /// What a program with limits reaches outside. It ends with the program.
    connections: Option<Ready>,
    _login: Option<Socket>,
    /// Tells what the agent starts apart from the agent itself.
    pub(crate) started: Started,
}

impl Program {
    pub(crate) async fn start(tools: &Tools, start: &StartTurn) -> Result<Self> {
        let mut harness = tools.harness(&start.harness, start.account).await?;
        let mut server = tool_server(tools, start).await?;
        let (browser, mut notices) = match browser(tools, start).await {
            Ok(browser) => (browser, Vec::new()),
            Err(why) => (None, vec![format!("{} has no browser: {why}", harness.title)]),
        };
        let browser_hint = browser.as_ref().map(Browser::hint);
        // Whether the program can use MCP is only known once it runs, and its environment can't change then.
        let mut commands = (server.is_some() || browser.is_some())
            .then(|| open_socket(tools, server.clone(), browser.clone(), &mut harness));
        if harness.tools == ToolsAs::Commands {
            server = None;
        }
        let gets_server = server.is_some();
        // Also when it is still empty, because a program can't be told about it later.
        let files = files_folder(&tools.setup.home, start.workspace);
        fs::create_dir_all(&files).await?;
        let folder = PathBuf::from(&start.folder);
        let place = Spot {
            name: &start.workspace.to_string(),
            folder: &folder,
            notes: Some(tools.setup.home.join("notes").join(start.workspace.to_string())),
            more_folders: vec![files.clone()],
        };
        let is_limited = start.limits.runs_in == RunsIn::Machine && !start.limits.is_unlimited();
        let who = Who::Agent(start.agent);
        let started = tools.processes.starting(Starter { workspace: start.workspace, who }, is_limited);
        harness.environment.extend(readable(&tools.setup, &start.limits).await?);
        harness.environment.extend([started.mark.clone()].map(|(name, value)| (name.into(), value)));
        let (mut launch, mut connections, mut login) = (None, None, None);
        if let Some(limited) =
            tools.limit_harness(&harness, start.account, &start.limits, place, server.clone()).await?
        {
            started.reached_by(limited.keep.back.clone());
            if let (Some(browser), Some(back)) = (&browser, &limited.keep.back) {
                browser.lead_to(back);
            }
            (launch, server, connections) = (Some(limited.launch), limited.tools, Some(limited.keep));
            login = limited.login;
        }
        let more_folders = vec![files];
        let process = Some(Arc::clone(&started.process));
        let options = Start {
            folder,
            more_folders,
            session: start.session.clone(),
            fork_at: start.fork_at.clone(),
            tools: server,
            for_question: false,
            launch,
            process,
        };
        let (session, outputs) = Session::start(&harness, options).await?;
        let mut hint = if start.tools.is_empty() { browser_hint } else { Some(HINT) };
        if gets_server && session.takes_tools() {
            hint = browser_hint;
            commands = commands.filter(|_| browser_hint.is_some());
        }
        let commands = commands.transpose().unwrap_or_else(|why| {
            notices.push(format!("{} can't use the tools of Huxflux: {why}", harness.title));
            None
        });
        Ok(Self {
            harness: start.harness.clone(),
            account: start.account,
            folder: start.folder.clone(),
            session: Arc::new(session),
            outputs,
            settings: BTreeMap::new(),
            tools: start.tools.clone(),
            notice: (!notices.is_empty()).then(|| notices.join(" ")),
            heard: Vec::new(),
            from_start: start.session.is_none(),
            hint: hint.filter(|_| commands.is_some()),
            _commands: commands,
            limits: start.limits.clone(),
            connections,
            _login: login,
            started,
        })
    }

    /// Why it failed, if it seems to be `error`.
    pub(crate) fn explained(&self, error: Error) -> Error {
        self.connections.as_ref().and_then(Ready::replaced).map_or(error, |path| replaced(&path))
    }

    /// Whether it can go on with this turn. If not, the conversation continues in a new program.
    pub(crate) fn fits(&self, start: &StartTurn) -> bool {
        self.harness == start.harness
            && self.account == start.account
            && self.folder == start.folder
            && self.tools == start.tools
            && start.fork_at.is_none()
            && self.limits == start.limits
            && Some(self.session.id()) == start.session.as_deref()
            // Only a new program goes back to what the harness itself would choose.
            && self.settings.keys().all(|name| start.settings.contains_key(name))
    }

    /// Between turns, so most of what the program says meanwhile belongs to nothing. It must be read all the same.
    pub(crate) async fn apply(&mut self, settings: &BTreeMap<String, Value>) -> Result<()> {
        self.settings.clone_from(settings);
        hear_during(&mut self.outputs, &mut self.heard, self.session.apply(settings)).await
    }

    /// Without a program, it never comes.
    pub(crate) async fn next(open: &mut Option<Self>) -> Option<Output> {
        match open {
            Some(open) => open.outputs.recv().await,
            None => pending().await,
        }
    }

    /// Fails if this is a command that the agent doesn't have now, because it would read it as words.
    pub(crate) async fn check(&self, message: &Input, patience: Duration) -> Result<()> {
        if !message.command || self.session.runs(&message.text, patience).await == Some(true) {
            return Ok(());
        }
        let name = command_word(&message.text).unwrap_or_default();
        let text = format!("The agent has no command /{name} now, so nothing was sent to it.");
        Err(Error::not_found("command_not_found", text))
    }

    /// The user's message as the agent gets it.
    pub(crate) fn worded(&mut self, mut message: Message) -> Message {
        // A command would get it as its argument.
        if !message.command
            && let Some(hint) = self.hint.take()
        {
            message.text = format!("{}\n\n{hint}", message.text).trim_start().into();
        }
        message
    }
}

async fn hear_during<T>(
    outputs: &mut mpsc::Receiver<Output>,
    heard: &mut Vec<Output>,
    work: impl Future<Output = T>,
) -> T {
    let mut work = pin!(work);
    let mut hear = |output| {
        if matches!(output, Output::Title(_)) || is_usage(&output) {
            heard.push(output);
        }
    };
    let result = loop {
        tokio::select! {
            biased;
            Some(output) = outputs.recv() => hear(output),
            result = &mut work => break result,
        }
    };
    // What came together with the result was still said before the next turn.
    while let Ok(output) = outputs.try_recv() {
        hear(output);
    }
    result
}

fn open_socket(
    tools: &Tools,
    server: Option<ToolServer>,
    browser: Option<Browser>,
    harness: &mut Harness,
) -> std::result::Result<Socket, String> {
    let hux = tools.setup.hux.as_ref().ok_or("`hux` is missing on this machine.")?;
    Socket::open(&tools.setup.home, hux, server, browser, harness).map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use huxflux_kernel::EntryId;

    use super::*;

    #[tokio::test]
    async fn what_arrives_together_with_the_result_belongs_to_the_time_before() {
        let (sender, mut outputs) = mpsc::channel(4);
        let work = async {
            sender.send(Output::Text { id: EntryId::generate(), text: "late".into() }).await.unwrap();
            sender.send(Output::Title("A name".into())).await.unwrap();
        };
        let mut heard = Vec::new();
        hear_during(&mut outputs, &mut heard, work).await;
        assert!(matches!(&heard[..], [Output::Title(title)] if title == "A name"));
        assert!(outputs.try_recv().is_err(), "nothing is left for the next turn");
    }
}
