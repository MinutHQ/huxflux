//! Terminals for the user in workspaces. They live here, so they go on while nobody looks or the hub is away.

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use huxflux_kernel::{Error, ErrorKind, Result, TerminalId, WorkspaceId};
use huxflux_protocol::{
    Limits, OpenSignIn, OpenTerminal, RunSetup, SetupDone, Terminal, TerminalEnd, TerminalOutput,
    TerminalPlace, TerminalRuns, TerminalSize,
};
use tokio::process::Command;

use crate::{
    runner_commands::{Tools, lock},
    runner_limits::Spot,
    runner_remains::name_of,
    runner_starters::{Starter, Who},
    runner_terminal::{Job, Session},
};

const MOST_IN_ONE_WORKSPACE: usize = 10;
const MOST: usize = 50;
/// Until an app shows it.
const SETUP_SIZE: TerminalSize = TerminalSize { columns: 120, rows: 30 };
/// The end, where a script says why it failed.
const SETUP_OUTPUT: usize = 4 * 1024;
const LONGEST_WAIT: Duration = Duration::from_secs(30);

pub(crate) struct Terminals {
    tools: Arc<Tools>,
    all: Mutex<HashMap<TerminalId, Open>>,
    /// One at a time, so that the limits hold.
    opening: tokio::sync::Mutex<()>,
}

#[derive(Clone)]
struct Open {
    /// Missing where the user signs in to a harness.
    workspace: Option<WorkspaceId>,
    title: String,
    runs: TerminalRuns,
    limited: bool,
    started_at_ms: i64,
    /// The name of the shell, if a user types there.
    shell: Option<String>,
    session: Session,
}

/// What to start in a terminal.
pub(crate) struct Start {
    pub(crate) id: TerminalId,
    pub(crate) workspace: WorkspaceId,
    pub(crate) runs: TerminalRuns,
    /// Missing for a shell.
    pub(crate) script: Option<String>,
    pub(crate) limits: Limits,
    pub(crate) size: TerminalSize,
}

impl Terminals {
    pub(crate) fn new(tools: Arc<Tools>) -> Self {
        Self { tools, all: Mutex::default(), opening: tokio::sync::Mutex::default() }
    }

    pub(crate) async fn open(
        &self,
        OpenTerminal { id, workspace, script, limits, size }: OpenTerminal,
    ) -> Result<Terminal> {
        let runs = if script.is_some() { TerminalRuns::RunScript } else { TerminalRuns::Shell };
        self.start(Start { id, workspace, runs, script, limits, size }).await?;
        let opened = lock(&self.all).get(&id).map(|open| open.describe(id));
        opened.ok_or_else(gone)
    }

    /// Returns when the script has ended. Then the terminal still shows what it printed.
    pub(crate) async fn run_setup(&self, run: RunSetup) -> Result<SetupDone> {
        let RunSetup { workspace, terminal: id, script, limits } = run;
        let (runs, script) = (TerminalRuns::SetupScript, Some(script));
        let session = self.start(Start { id, workspace, runs, script, limits, size: SETUP_SIZE }).await?;
        let (TerminalEnd { exit }, output) = session.finished().await;
        let start = output.ceil_char_boundary(output.len().saturating_sub(SETUP_OUTPUT));
        Ok(SetupDone { exit, output: output.get(start..).unwrap_or_default().to_owned() })
    }

    /// Starting one again with the same ID changes nothing.
    pub(crate) async fn start(&self, start: Start) -> Result<Session> {
        let Start { id, workspace, runs, script, limits, size } = start;
        let _turn = self.opening.lock().await;
        if let Some(open) = lock(&self.all).get(&id) {
            return Ok(open.session.clone());
        }
        self.make_room(Some(workspace))?;
        let place = self.tools.open(workspace).await?;
        let name = id.to_string();
        let spot = Spot {
            name: &name,
            folder: &place.workspace.folder,
            notes: Some(place.workspace.notes.clone()),
            more_folders: Vec::new(),
        };
        let limited = self.tools.limit_terminal(&limits, spot, script.as_deref()).await?;
        let (mut command, shell) = if let Some(ready) = &limited {
            let mut command = Command::new(&ready.program);
            command.args(&ready.arguments).env_clear().envs(&ready.environment);
            (command, PathBuf::from(LIMITED_SHELL))
        } else {
            let mut command = self.own_shell(script.as_deref());
            // The user signs in there.
            command.envs(self.tools.setup.share_logins(self.tools.harnesses.all().all()).await?);
            (command, self.tools.setup.shell.clone())
        };
        command.current_dir(&place.workspace.folder);
        let is_limited = limited.is_some();
        let who = if runs == TerminalRuns::SetupScript { Who::Setup(id) } else { Who::Terminal(id) };
        let started = self.tools.processes.starting(Starter { workspace, who }, is_limited);
        command.env(started.mark.0, &started.mark.1);
        started.reached_by(limited.as_ref().and_then(|ready| ready.back.clone()));
        let session = Session::start(command, size, limited, started)?;
        let name = shell.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let open = Open {
            workspace: Some(workspace),
            title: match runs {
                TerminalRuns::SetupScript => "Setup".into(),
                TerminalRuns::RunScript => "Run".into(),
                TerminalRuns::Shell | TerminalRuns::SignIn => name.clone(),
            },
            shell: (runs == TerminalRuns::Shell).then_some(name),
            runs,
            limited: is_limited,
            started_at_ms: jiff::Timestamp::now().as_millisecond(),
            session: session.clone(),
        };
        lock(&self.all).insert(id, open);
        Ok(session)
    }

    /// For the user, with everything that they can reach themselves, because the harness saves the login.
    pub(crate) async fn open_sign_in(&self, new: OpenSignIn) -> Result<Terminal> {
        let OpenSignIn { id, harness, account, size } = new;
        let _turn = self.opening.lock().await;
        if let Some(open) = lock(&self.all).get(&id) {
            return Ok(open.describe(id));
        }
        self.make_room(None)?;
        let harness = self.tools.harness(&harness, account).await?;
        let Some(script) = &harness.sign_in else {
            let text = format!("Huxflux doesn't know how to sign in to {}.", harness.title);
            return Err(Error::conflict("no_sign_in", text));
        };
        let mut command = self.own_shell(Some(script));
        command.envs(&harness.environment).current_dir(&self.tools.setup.user_home);
        // It belongs to no workspace, so this is one that nobody can ask for.
        let user = Starter { workspace: WorkspaceId::generate(), who: Who::SignIn(id) };
        let started = self.tools.processes.starting(user, false);
        command.env(started.mark.0, &started.mark.1);
        let open = Open {
            workspace: None,
            title: format!("Sign in to {}", harness.title),
            runs: TerminalRuns::SignIn,
            shell: None,
            limited: false,
            started_at_ms: jiff::Timestamp::now().as_millisecond(),
            session: Session::start(command, size, None, started)?,
        };
        let opened = open.describe(id);
        lock(&self.all).insert(id, open);
        Ok(opened)
    }

    /// Forgets the oldest one that has ended if there are too many.
    fn make_room(&self, workspace: Option<WorkspaceId>) -> Result<()> {
        let mut all = lock(&self.all);
        for (most, only_here) in [(MOST_IN_ONE_WORKSPACE, true), (MOST, false)] {
            let counted = |open: &Open| !only_here || open.workspace == workspace;
            if all.values().filter(|open| counted(open)).count() < most {
                continue;
            }
            // IDs sort by time.
            let ended = all.iter().filter(|(_, open)| counted(open) && open.session.ended().is_some());
            let oldest = ended.map(|(id, _)| *id).min().ok_or_else(|| {
                let text = "Too many terminals are open. Close one first.";
                Error::new(ErrorKind::Limited, "too_many_terminals", text)
            })?;
            all.remove(&oldest);
        }
        Ok(())
    }

    fn own_shell(&self, script: Option<&str>) -> Command {
        let mut command;
        if let Some(script) = script {
            command = Command::new("/bin/sh");
            command.args(["-c", script]);
        } else {
            command = Command::new(&self.tools.setup.shell);
            // Like a terminal on a Mac does, because this process may not have the user's settings.
            command.arg("-l");
        }
        command.envs(SURROUNDINGS);
        command
    }

    /// The processes of shells that a user types into. One that was replaced by another program isn't among them.
    pub(crate) async fn waiting_shells(&self) -> Vec<u32> {
        let shells: Vec<_> = {
            let all = lock(&self.all);
            all.values().filter_map(|open| Some((open.session.program()?, open.shell.clone()?))).collect()
        };
        let mut waiting = Vec::new();
        for (process, shell) in shells {
            if name_of(process).await.is_some_and(|name| !name.is_empty() && shell.starts_with(&name)) {
                waiting.push(process);
            }
        }
        waiting
    }

    /// Oldest first.
    pub(crate) fn list(&self, workspace: Option<WorkspaceId>) -> Vec<Terminal> {
        let all = lock(&self.all);
        let mut found: Vec<_> = all
            .iter()
            .filter(|(_, open)| open.workspace == workspace)
            .map(|(id, open)| open.describe(*id))
            .collect();
        found.sort_by_key(|terminal| terminal.id);
        found
    }

    fn at(&self, TerminalPlace { workspace, terminal }: TerminalPlace) -> Result<Session> {
        let all = lock(&self.all);
        let open = all.get(&terminal).filter(|open| open.workspace == workspace);
        open.map(|open| open.session.clone()).ok_or_else(gone)
    }

    pub(crate) async fn read(
        &self,
        place: TerminalPlace,
        after: u64,
        wait_ms: u64,
    ) -> Result<TerminalOutput> {
        let wait = Duration::from_millis(wait_ms).min(LONGEST_WAIT);
        Ok(self.at(place)?.read(after, wait).await)
    }

    pub(crate) async fn pass(&self, place: TerminalPlace, job: Job) -> Result<()> {
        self.at(place)?.pass(job).await?;
        self.tools.processes.typed();
        Ok(())
    }

    pub(crate) fn close(&self, place: TerminalPlace) {
        if let Ok(session) = self.at(place) {
            session.end();
            lock(&self.all).remove(&place.terminal);
        }
    }

    /// Ends what the user started with a click, and not where they type.
    pub(crate) fn close_scripts(&self, workspace: WorkspaceId) {
        lock(&self.all).retain(|_, open| {
            let is_script = open.workspace == Some(workspace) && open.runs == TerminalRuns::RunScript;
            if is_script {
                open.session.end();
            }
            !is_script
        });
    }

    /// Where something still runs.
    pub(crate) fn in_use(&self, workspace: WorkspaceId) -> Vec<TerminalId> {
        let all = lock(&self.all);
        let is_used = |open: &Open| open.workspace == Some(workspace) && open.session.ended().is_none();
        all.iter().filter(|(_, open)| is_used(open)).map(|(id, _)| *id).collect()
    }

    /// Returns when everything there has ended, so that the folder can be removed.
    pub(crate) async fn close_all(&self, workspace: WorkspaceId) {
        let _turn = self.opening.lock().await;
        let mut closed = Vec::new();
        lock(&self.all).retain(|_, open| {
            if open.workspace == Some(workspace) {
                open.session.end();
                closed.push(open.session.clone());
            }
            open.workspace != Some(workspace)
        });
        for session in closed {
            session.finished().await;
        }
        // Also what cut itself loose, and what an agent left. Nobody could find it afterwards.
        self.tools.processes.stop_all(workspace).await;
    }
}

impl Drop for Terminals {
    fn drop(&mut self) {
        for open in lock(&self.all).values() {
            open.session.end();
        }
    }
}

impl Open {
    fn describe(&self, id: TerminalId) -> Terminal {
        Terminal {
            id,
            title: self.title.clone(),
            runs: self.runs,
            size: self.session.size(),
            limited: self.limited,
            started_at_ms: self.started_at_ms,
            ended: self.session.ended(),
        }
    }
}

/// Every system has it at this place, unlike the user's own.
const LIMITED_SHELL: &str = "/bin/sh";

pub(crate) const SURROUNDINGS: [(&str, &str); 2] = [("TERM", "xterm-256color"), ("COLORTERM", "truecolor")];

fn gone() -> Error {
    Error::not_found("terminal_not_found", "There is no such terminal any more.")
}
