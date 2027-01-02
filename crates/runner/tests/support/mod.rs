//! A real hub and a real runner. Only the agent is fake, and it runs as a real program.

use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    time::Duration,
};

use huxflux_agents::{
    Activity, AgentsListener, Delivery, Entry, NewAgent, NewMessage, agent, create_agent, send_message,
    transcript,
};
use huxflux_harness::{Harness, Harnesses, Questions, ToolsAs};
use huxflux_kernel::{AgentId, EntryId, MachineId, RepositoryId, Result, Supervisor};
use huxflux_policy::{Attempted, Caller, Scope};
use huxflux_profiles::{Access, set_access};
use huxflux_protocol::{AccessLevel, Browser, RunsIn};
use huxflux_runner::{Channel, Ended, FileServer, Runner, Setup, Timing};
use huxflux_tasks::TasksListener;
use huxflux_testkit::{
    Hub,
    fake_agent::{ARGUMENTS, SWITCH},
};
use huxflux_usage::UsageListener;
use huxflux_workspaces::{
    Workspace, WorkspaceState, add_repository, remove_workspace, set_repository_folder, workspace,
};
use tempfile::TempDir;
use tokio::{
    process::Command,
    sync::watch,
    task::JoinHandle,
    time::{sleep, timeout},
};
use tokio_util::sync::CancellationToken;

/// What a shell says of a file that isn't given to it. On a Mac it is there, but can't be opened.
pub(crate) const HIDDEN: &str =
    if cfg!(target_os = "macos") { "Operation not permitted" } else { "No such file" };
/// What it says when it may only read.
pub(crate) const CLOSED: &str =
    if cfg!(target_os = "macos") { "Operation not permitted" } else { "Read-only" };

/// What holds the limits here.
pub(crate) const LIMITER: &str = if cfg!(target_os = "macos") { "/usr/bin/sandbox-exec" } else { "bwrap" };

pub(crate) const SOON: Duration = Duration::from_secs(20);

pub(crate) fn fake(name: &str, quirks: &str) -> Harness {
    Harness {
        name: name.into(),
        title: "Fake".into(),
        program: std::env::current_exe().unwrap().to_str().unwrap().into(),
        arguments: ARGUMENTS.map(Into::into).into(),
        environment: BTreeMap::from([(SWITCH.into(), quirks.into())]),
        uses: None,
        install: None,
        sign_in: Some("fake login".into()),
        tools: ToolsAs::Mcp,
        questions: Questions { small_models: vec!["small".into()], ..Questions::default() },
        needs: Some(huxflux_harness::Needs::default()),
        shared_login: None,
        accounts: None,
        keychain: None,
        skills: None,
        answer_tokens: None,
    }
}

pub(crate) fn setup(home: &Path, quirks: &str) -> Setup {
    let missing =
        Harness { program: "not-here".into(), install: Some("get it".into()), ..fake("missing", "") };
    let mut harnesses = Harnesses::built_in().unwrap();
    harnesses.add(&serde_json::to_string(&[fake("fake", quirks), missing]).unwrap()).unwrap();
    // So that the tests don't depend on what this computer has.
    let path = vec![home.join("no-programs")];
    Setup { grace: Duration::from_millis(500), ..Setup::new(home.join("huxflux"), path, harnesses) }
}

pub(crate) struct Process {
    pub(crate) runner: Runner,
    stop: CancellationToken,
    service: JoinHandle<anyhow::Result<()>>,
}

impl Process {
    pub(crate) fn start(setup: Setup) -> Self {
        let (runner, service) = Runner::open(setup).unwrap();
        let stop = CancellationToken::new();
        let stopped = stop.clone().cancelled_owned();
        let service = tokio::spawn(Supervisor::new(SOON).with(service).run(stopped));
        Self { runner, stop, service }
    }

    pub(crate) async fn end(self) {
        self.stop.cancel();
        drop(self.runner);
        self.service.await.unwrap().unwrap();
    }
}

pub(crate) struct Machine {
    pub(crate) hub: Hub,
    pub(crate) id: MachineId,
    pub(crate) files: TempDir,
    pub(crate) setup: Setup,
    process: Option<Process>,
    connection: JoinHandle<Result<Ended>>,
}

impl Machine {
    pub(crate) async fn start(quirks: &str, change: impl FnOnce(&mut Setup)) -> Self {
        let migrations = [
            huxflux_policy::MIGRATIONS,
            huxflux_profiles::MIGRATIONS,
            huxflux_access::MIGRATIONS,
            huxflux_machines::MIGRATIONS,
            huxflux_sandboxes::MIGRATIONS,
            huxflux_files::MIGRATIONS,
            huxflux_workspaces::MIGRATIONS,
            huxflux_tools::MIGRATIONS,
            huxflux_agents::MIGRATIONS,
            huxflux_usage::MIGRATIONS,
            huxflux_artifacts::MIGRATIONS,
            huxflux_tasks::MIGRATIONS,
        ];
        let hub = huxflux_testkit::hub_with_files(&migrations, |files| {
            UsageListener(TasksListener(AgentsListener::new(files.clone())))
        });
        limit(&hub, FULL).await;
        let (id, token) = hub.pair_with_token().await;
        // On a Mac, the usual one is behind a link, and homes are not.
        let files = TempDir::new_in(std::env::temp_dir().canonicalize().unwrap()).unwrap();
        let mut setup = setup(files.path(), quirks);
        let token = watch::Sender::new(token.into()).subscribe();
        // Nothing answers there, unless a test puts something else here.
        let nowhere = "http://127.0.0.1:9".into();
        setup.files = Some(FileServer { http: reqwest::Client::new(), hub: nowhere, token });
        change(&mut setup);
        let process = Process::start(setup.clone());
        let connection = connect(&hub, id, &process.runner);
        Self { hub, id, files, setup, process: Some(process), connection }
    }

    pub(crate) async fn cut(&mut self) {
        self.connection.abort();
        (&mut self.connection).await.unwrap_err();
    }

    pub(crate) fn reconnect(&mut self) {
        self.connection = connect(&self.hub, self.id, &self.process.as_ref().unwrap().runner);
    }

    pub(crate) async fn shut_down(&mut self) {
        self.cut().await;
        self.process.take().unwrap().end().await;
    }

    /// As if the runner or its machine had stopped and started again.
    pub(crate) async fn restart(&mut self) {
        self.shut_down().await;
        self.start_again();
    }

    pub(crate) fn start_again(&mut self) {
        self.process = Some(Process::start(self.setup.clone()));
        self.reconnect();
    }

    pub(crate) async fn try_create(&self, new: NewAgent) -> AgentId {
        match self.hub.write(move |tx| create_agent(tx, Caller::User, new)).await.unwrap() {
            Attempted::Done(id) => id,
            Attempted::NotAllowed(decision) => panic!("{decision:?}"),
        }
    }

    pub(crate) fn new_agent(&self) -> NewAgent {
        NewAgent {
            account: None,
            name: Some("worker".into()),
            message: None,
            harness: "fake".into(),
            machine: self.id,
            repository: None,
            base: None,
            project: None,
            direct: false,
            access: None,
            settings: BTreeMap::new(),
        }
    }

    pub(crate) async fn agent(&self) -> AgentId {
        self.try_create(self.new_agent()).await
    }

    pub(crate) async fn send(&self, to: AgentId, text: &str, delivery: Delivery) -> EntryId {
        let new = NewMessage { text: text.into(), delivery, ..NewMessage::default() };
        self.hub.write(move |tx| send_message(tx, Caller::User, to, new)).await.unwrap()
    }

    pub(crate) async fn say(&self, to: AgentId, text: &str) -> EntryId {
        self.send(to, text, Delivery::NextTurn).await
    }

    pub(crate) async fn activity(&self, id: AgentId) -> Activity {
        self.hub.read(move |connection| agent(connection, id)).await.activity
    }

    pub(crate) async fn until_activity(&self, id: AgentId, wanted: Activity) {
        let waiting = async {
            while self.activity(id).await != wanted {
                sleep(Duration::from_millis(5)).await;
            }
        };
        assert!(timeout(SOON, waiting).await.is_ok(), "{:?}, not {wanted:?}", self.activity(id).await);
    }

    /// Oldest first.
    pub(crate) async fn transcript(&self, id: AgentId) -> Vec<Entry> {
        let mut entries = self.hub.read(move |connection| transcript(connection, id, None, 1000)).await;
        entries.reverse();
        entries
    }

    pub(crate) async fn texts(&self, id: AgentId) -> Vec<String> {
        let entries = self.transcript(id).await;
        entries.iter().map(|entry| entry.content["text"].as_str().unwrap_or("-").to_owned()).collect()
    }

    pub(crate) async fn until_texts(&self, id: AgentId, wanted: &[&str]) {
        let waiting = async {
            while self.texts(id).await != wanted {
                sleep(Duration::from_millis(5)).await;
            }
        };
        assert!(timeout(SOON, waiting).await.is_ok(), "{:?}, not {wanted:?}", self.texts(id).await);
    }

    /// How the newest turn ended, with the reason if it failed.
    pub(crate) async fn outcome(&self, id: AgentId) -> (String, Option<String>) {
        self.until_activity(id, Activity::Idle).await;
        let sql = "SELECT state, failure_code FROM agents_turns WHERE agent = ?1 ORDER BY id DESC LIMIT 1";
        let read = move |connection: &rusqlite::Connection| {
            Ok(connection.query_row(sql, [id.to_string()], |row| Ok((row.get(0)?, row.get(1)?)))?)
        };
        self.hub.read(read).await
    }
}

pub(crate) type Choice = (RunsIn, AccessLevel);
pub(crate) const FULL: Choice = (RunsIn::Machine, AccessLevel::Full);
pub(crate) const LIMITED: Choice = (RunsIn::Machine, AccessLevel::Limited);
pub(crate) const LOCAL: Choice = (RunsIn::LocalSandbox, AccessLevel::Limited);
pub(crate) const CLOUD: Choice = (RunsIn::CloudSandbox, AccessLevel::Limited);

/// What all agents can access, unless a test says something else about one.
pub(crate) async fn limit(hub: &Hub, (runs_in, level): Choice) {
    let access = Some(Access { runs_in, level, profile: None, browser: Browser::None });
    hub.write(move |tx| set_access(tx, Caller::User, Scope::Default, access)).await.unwrap();
}

fn connect(hub: &Hub, machine: MachineId, runner: &Runner) -> JoinHandle<Result<Ended>> {
    let (outgoing, incoming) = hub.open(machine);
    let runner = runner.clone();
    tokio::spawn(async move { runner.serve(Channel { incoming, outgoing }, Timing::default()).await })
}

pub(crate) async fn git(folder: &Path, arguments: &[&str]) -> String {
    let who = ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"];
    let output = Command::new("git").current_dir(folder).args(who).args(arguments).output().await.unwrap();
    assert!(output.status.success(), "{arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap().trim_end().to_owned()
}

pub(crate) async fn repository(at: PathBuf) -> PathBuf {
    tokio::fs::create_dir_all(&at).await.unwrap();
    git(&at, &["init", "--quiet", "--initial-branch=main"]).await;
    tokio::fs::write(at.join("a.txt"), "a\n").await.unwrap();
    git(&at, &["add", "--all"]).await;
    git(&at, &["commit", "--quiet", "--message", "first"]).await;
    at
}

pub(crate) async fn with_repository() -> (Machine, PathBuf, RepositoryId) {
    let machine = Machine::start("", |_| {}).await;
    let folder = repository(machine.files.path().join("app")).await;
    let id = add(&machine, &folder).await;
    (machine, folder, id)
}

/// Tells the hub about a folder with work in it.
pub(crate) async fn add(machine: &Machine, folder: &Path) -> RepositoryId {
    let id = machine.hub.write(|tx| add_repository(tx, Caller::User, "app", None)).await.unwrap();
    let (at, path) = (machine.id, folder.to_str().unwrap().to_owned());
    machine.hub.write(move |tx| set_repository_folder(tx, Caller::User, id, at, &path)).await.unwrap();
    id
}

pub(crate) async fn workspace_of(machine: &Machine, id: AgentId) -> Workspace {
    let read = move |connection: &rusqlite::Connection| {
        let agent = agent(connection, id)?;
        Ok(workspace(connection, agent.workspace)?.unwrap())
    };
    machine.hub.read(read).await
}

pub(crate) async fn wait_while(machine: &Machine, id: AgentId, state: WorkspaceState) -> Workspace {
    let waiting = async {
        loop {
            let workspace = workspace_of(machine, id).await;
            if workspace.state != state {
                return workspace;
            }
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, waiting).await.unwrap()
}

pub(crate) async fn remove(machine: &Machine, id: AgentId, discard: bool) -> Workspace {
    let workspace = workspace_of(machine, id).await.id;
    machine.hub.write(move |tx| remove_workspace(tx, Caller::User, workspace, discard)).await.unwrap();
    wait_while(machine, id, WorkspaceState::Removing).await
}
