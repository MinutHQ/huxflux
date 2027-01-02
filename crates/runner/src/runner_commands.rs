use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

use anyhow::Context;
use huxflux_chrome::Chrome;
use huxflux_kernel::{CommandId, Error, ErrorKind, Result, WorkspaceId};
use huxflux_protocol::{
    ANSWER, ASK, Attachment, FETCH_FILE, FOLLOW_CHANGES, FORGET_CRASH, FORGET_CREDENTIAL, Failure, FetchFile,
    ForgetCredential, GiveAnswer, HARNESSES, KnownAccess, KnownHarness, KnownHarnesses, MACHINE_ACCESS,
    MERGE, PREPARE_WORKSPACE, READ_CHANGES, REMOVE_WORKSPACE, RENAME_LINE, RESTORE_FILES, RUN_GATES,
    RUN_SETUP, RemoveWorkspace, RestoreFiles, RunnerCommand, SEND_INPUT, SET_HARNESSES, START_TURN,
    STOP_PROGRAMS, STOP_TURN, SendInput, SetHarnesses, StopPrograms, StopTurn,
};
use huxflux_vcs::Systems;
use serde::{Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::{
    runner_agents::{Agents, Job},
    runner_ask::Asking,
    runner_buffer::{Buffer, BufferService, Write},
    runner_chats::Chats,
    runner_files::share,
    runner_harnesses::AddedHarnesses,
    runner_hux::prepare,
    runner_pages::{chrome, follow_chrome, profiles},
    runner_processes::Processes,
    runner_remains::Remains,
    runner_setup::Setup,
    runner_shots::Shots,
    runner_streams::Streams,
    runner_systems::built_in,
    runner_terminals::Terminals,
    runner_updates::Update,
    runner_work::Work,
    runner_workspaces::Workspaces,
};

/// Everything on this machine. Its agents end when the last copy is dropped.
#[derive(Clone)]
pub struct Runner {
    pub(crate) tools: Arc<Tools>,
    pub(crate) agents: Arc<Agents>,
    pub(crate) workspaces: Arc<Workspaces>,
    asking: Arc<Asking>,
    pub(crate) chats: Arc<Chats>,
    pub(crate) terminals: Arc<Terminals>,
    pub(crate) update: Arc<Update>,
}

pub(crate) struct Tools {
    pub(crate) buffer: Buffer,
    pub(crate) setup: Setup,
    pub(crate) work: Work,
    pub(crate) systems: Systems,
    pub(crate) harnesses: AddedHarnesses,
    /// The browsers of agents, as clients see them.
    pub(crate) screens: huxflux_live::Screens,
    pub(crate) shots: Shots,
    /// The user's own, if this can be one of their computers.
    chrome: Option<Chrome>,
    /// For agents' browsers that run next to our limits.
    pub(crate) profiles: PathBuf,
    pub(crate) processes: Processes,
    pub(crate) remains: Remains,
    pub(crate) streams: Streams,
    /// Commands whose result is not saved yet.
    working_on: Mutex<HashSet<CommandId>>,
}

pub(crate) fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Tools {
    pub(crate) fn chrome(&self) -> Result<&Chrome> {
        let why = "The user's Chrome can't be used from here.";
        self.chrome.as_ref().ok_or_else(|| Error::conflict("chrome_missing", why))
    }

    pub(crate) async fn reply(&self, command: CommandId, result: Result<impl Serialize>) -> Result<()> {
        let result = match result {
            Ok(value) => Ok(serde_json::to_value(value)?),
            Err(error) => Err(failure(&error)),
        };
        self.buffer.add(Write::Reply { command, result }).await?;
        self.done(command).await
    }

    /// The result must have been given to the buffer.
    pub(crate) async fn done(&self, command: CommandId) -> Result<()> {
        // From here on, the saved result says that it is done.
        self.buffer.ask(|_| Ok(())).await?;
        lock(&self.working_on).remove(&command);
        Ok(())
    }
}

/// The cause is included, because this machine and the hub belong to the same user.
pub(crate) fn failure(error: &Error) -> Failure {
    let message = match error.kind() {
        ErrorKind::Internal => format!("Something went wrong on the machine. {error}"),
        _ => error.message().into(),
    };
    Failure { code: error.code().into(), message }
}

impl Runner {
    /// Blocks for a moment, so call it at the start. Needs a running Tokio.
    pub fn open(mut setup: Setup) -> anyhow::Result<(Self, BufferService)> {
        for (name, program) in &setup.programs {
            setup.harnesses.set_program(name, program).map_err(|error| anyhow::anyhow!("{error}"))?;
        }
        std::fs::DirBuilder::new()
            .recursive(true)
            .create(&setup.home)
            .context("create the runner's folder")?;
        let (buffer, service) = Buffer::open(&setup.home.join("runner.db"), setup.max_buffer)?;
        // After the buffer, which makes sure that no other runner uses this folder.
        if let Some(hux) = &setup.hux {
            prepare(&setup.home, hux).context("prepare the tools of agents")?;
        }
        let known = service.workspaces()?;
        let harnesses = AddedHarnesses::open(&setup);
        let remains = Remains { runner: buffer.id(), workspaces: setup.home.join("workspaces") };
        let chrome = chrome(&setup);
        if let Some(chrome) = &chrome {
            follow_chrome(chrome, buffer.clone());
        }
        let profiles = profiles(&setup);
        let tools = Arc::new(Tools {
            processes: Processes::new(buffer.clone(), &setup),
            buffer,
            setup,
            work: Work::default(),
            systems: built_in(),
            harnesses,
            screens: huxflux_live::Screens::default(),
            shots: Shots::default(),
            chrome,
            profiles,
            remains,
            streams: Streams::default(),
            working_on: Mutex::default(),
        });
        let runner = Self {
            agents: Arc::new(Agents::new(Arc::clone(&tools))),
            workspaces: Arc::new(Workspaces::new(Arc::clone(&tools))),
            asking: Arc::new(Asking::new(Arc::clone(&tools))),
            chats: Arc::new(Chats::new(Arc::clone(&tools))),
            terminals: Arc::new(Terminals::new(Arc::clone(&tools))),
            update: Arc::default(),
            tools,
        };
        runner.workspaces.follow_all(known);
        Ok((runner, service))
    }

    pub(crate) fn buffer(&self) -> &Buffer {
        &self.tools.buffer
    }

    pub(crate) fn version(&self) -> &str {
        &self.tools.setup.version
    }

    pub(crate) async fn report_abilities(&self) -> Result<()> {
        let mut harnesses = Vec::new();
        for harness in self.tools.harnesses.all().all() {
            harnesses.push(KnownHarness {
                name: harness.name.clone(),
                title: harness.title.clone(),
                installed: harness.installed(&self.tools.setup.path).await?.is_some(),
                install: harness.install.clone(),
                sign_in: harness.sign_in.clone(),
                accounts: self.tools.setup.can_have_accounts(harness),
            });
        }
        let data = serde_json::to_value(KnownHarnesses { harnesses })?;
        self.tools.buffer.add(Write::Event { kind: HARNESSES, data }).await?;
        let data = serde_json::to_value(KnownAccess { ways: self.tools.access().await })?;
        self.tools.buffer.add(Write::Event { kind: MACHINE_ACCESS, data }).await
    }

    /// Starts the work and returns. The hub repeats commands until it has the result, so known ones are ignored.
    pub(crate) async fn receive(&self, command: RunnerCommand) -> Result<()> {
        let id = command.id;
        // In this order, because a finished command moves from here to the buffer.
        if lock(&self.tools.working_on).contains(&id) {
            return Ok(());
        }
        if self.tools.buffer.ask(move |connection| crate::runner_store::has_answered(connection, id)).await? {
            return Ok(());
        }
        lock(&self.tools.working_on).insert(id);
        match self.start(command).await {
            Ok(()) => Ok(()),
            Err(error) => self.tools.reply(id, Err::<(), _>(error)).await,
        }
    }

    async fn start(&self, RunnerCommand { id, kind, data }: RunnerCommand) -> Result<()> {
        match kind.as_str() {
            PREPARE_WORKSPACE => {
                let (prepare, workspaces) = (content(&kind, data)?, Arc::clone(&self.workspaces));
                self.in_background(id, async move { workspaces.prepare(prepare).await });
            }
            REMOVE_WORKSPACE => {
                let remove: RemoveWorkspace = content(&kind, data)?;
                let runner = self.clone();
                self.in_background(id, async move { runner.remove_workspace(remove).await });
            }
            // Waited for, so that a later one can't overtake it.
            FOLLOW_CHANGES => {
                let done = self.workspaces.follow_changes(content(&kind, data)?).await;
                self.tools.reply(id, done).await?;
            }
            READ_CHANGES => {
                let (read, workspaces) = (content(&kind, data)?, Arc::clone(&self.workspaces));
                self.in_background(id, async move { workspaces.read_changes(read).await });
            }
            MERGE => {
                let (merge, workspaces) = (content(&kind, data)?, Arc::clone(&self.workspaces));
                self.in_background(id, async move { workspaces.merge(merge).await });
            }
            RENAME_LINE => {
                let (rename, workspaces) = (content(&kind, data)?, Arc::clone(&self.workspaces));
                self.in_background(id, async move { workspaces.rename_line(rename).await });
            }
            ASK => {
                let (question, asking) = (content(&kind, data)?, Arc::clone(&self.asking));
                self.in_background(id, async move { asking.ask(question).await });
            }
            FETCH_FILE => {
                let fetch: FetchFile = content(&kind, data)?;
                let runner = self.clone();
                self.in_background(id, async move { runner.fetch_file(fetch).await });
            }
            RUN_GATES => {
                let (run, workspaces) = (content(&kind, data)?, Arc::clone(&self.workspaces));
                self.in_background(id, async move { workspaces.run_gates(run).await });
            }
            RUN_SETUP => {
                let (run, terminals) = (content(&kind, data)?, Arc::clone(&self.terminals));
                self.in_background(id, async move { terminals.run_setup(run).await });
            }
            RESTORE_FILES => {
                let restore: RestoreFiles = content(&kind, data)?;
                let runner = self.clone();
                self.in_background(id, async move { runner.restore_files(restore).await });
            }
            SET_HARNESSES => {
                let done = self.set_harnesses(content(&kind, data)?).await;
                self.tools.reply(id, done).await?;
            }
            FORGET_CREDENTIAL => {
                let forget: ForgetCredential = content(&kind, data)?;
                self.tools.setup.switches.turn_off(forget.id);
                self.tools.reply(id, Ok(())).await?;
            }
            FORGET_CRASH => {
                let done = self.tools.forget_crash(content(&kind, data)?).await;
                self.tools.reply(id, done).await?;
            }
            _ => self.start_for_agent(id, &kind, data).await?,
        }
        Ok(())
    }

    async fn start_for_agent(&self, id: CommandId, kind: &str, data: Value) -> Result<()> {
        match kind {
            STOP_PROGRAMS => {
                let stop: StopPrograms = content(kind, data)?;
                // Now, so that a later turn isn't among them.
                let (runner, before) = (self.clone(), self.agents.turns_of(stop.agent));
                self.in_background(id, async move { runner.stop_programs(stop, before).await });
            }
            START_TURN => self.agents.start(id, content(kind, data)?)?,
            SEND_INPUT => {
                let SendInput { turn, message } = content(kind, data)?;
                self.agents.pass(turn, Job::Input { command: id, turn, message })?;
            }
            ANSWER => {
                let GiveAnswer { turn, question, answer } = content(kind, data)?;
                self.agents.pass(turn, Job::Answer { command: id, turn, question, answer })?;
            }
            STOP_TURN => {
                let StopTurn { turn } = content(kind, data)?;
                self.agents.stop(turn)?;
                self.tools.reply(id, Ok(())).await?;
            }
            _ => return Err(too_old(kind)),
        }
        Ok(())
    }

    async fn set_harnesses(&self, SetHarnesses { harnesses }: SetHarnesses) -> Result<()> {
        self.tools.harnesses.replace(harnesses).await?;
        self.report_abilities().await
    }

    async fn remove_workspace(&self, remove: RemoveWorkspace) -> Result<()> {
        let workspace = remove.workspace;
        self.leave(workspace).await?;
        // Otherwise it can be refused, and then nothing should have ended.
        if remove.discard_changes {
            self.terminals.close_all(workspace).await;
        }
        self.workspaces.remove(remove).await?;
        self.terminals.close_all(workspace).await;
        Ok(())
    }

    async fn restore_files(&self, restore: RestoreFiles) -> Result<()> {
        self.leave(restore.workspace).await?;
        self.workspaces.restore(&restore).await
    }

    /// Ends idle programs there. Fails while an agent works.
    async fn leave(&self, workspace: WorkspaceId) -> Result<()> {
        match self.tools.known(workspace).await? {
            Some(known) => self.agents.leave(&known.folder),
            None => Ok(()),
        }
    }

    async fn fetch_file(&self, fetch: FetchFile) -> Result<Attachment> {
        let known = self.tools.known(fetch.workspace).await?;
        let known = known.ok_or_else(|| Error::not_found("no_workspace", "The workspace is gone."))?;
        share(&self.tools.setup, &known.folder, &fetch).await
    }

    fn in_background<T: Serialize + Send>(
        &self,
        command: CommandId,
        work: impl Future<Output = Result<T>> + Send + 'static,
    ) {
        let tools = Arc::clone(&self.tools);
        tokio::spawn(async move {
            // When the runner is stopping, the hub sends the command again later. Two at once would disturb each other.
            tokio::select! {
                () = tools.buffer.closed() => {}
                result = work => {
                    tools.reply(command, result).await.ok();
                }
            }
        });
    }
}

fn too_old(kind: &str) -> Error {
    Error::invalid("unknown_command", format!("This runner is too old for \"{kind}\". Update it."))
}

fn content<T: DeserializeOwned>(kind: &str, data: Value) -> Result<T> {
    serde_json::from_value(data)
        .map_err(|error| Error::invalid("invalid_command", format!("{kind}: {error}")))
}
