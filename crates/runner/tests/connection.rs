//! What a hub can rely on, message by message. The test is the hub.

use std::{collections::BTreeMap, path::PathBuf, time::Duration};

use crate::support::{Process, SOON, git, repository, setup};
use huxflux_kernel::{Account, AgentId, CommandId, EntryId, RepositoryId, Result, TurnId, WorkspaceId};
use huxflux_protocol::{
    AGENT_TOKEN, ASK, Ask, COMMAND_DONE, COMMAND_FAILED, Failure, HARNESSES, Hello, HubMessage, Input,
    KnownHarnesses, Limits, PREPARE_WORKSPACE, PrepareWorkspace, RUNNING, RepositorySource, RunnerCommand,
    RunnerEvent, RunnerMessage, Running, RunsIn, SEND_INPUT, START_TURN, STOP_TURN, SendInput, StartTurn,
    StopTurn, TURN_ENDED, WORKSPACE_LINE, WorkspaceLine, WorkspacePrepared,
};
use huxflux_runner::{Channel, Ended, Runner, Setup, Timing};
use serde::Serialize;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::{sync::mpsc, task::JoinHandle, time::timeout};

pub(crate) struct Link {
    sender: mpsc::Sender<HubMessage>,
    receiver: mpsc::Receiver<RunnerMessage>,
    serving: JoinHandle<Result<Ended>>,
}

impl Link {
    fn open(runner: &Runner, timing: Timing) -> Self {
        let (sender, incoming) = mpsc::channel(8);
        let (outgoing, receiver) = mpsc::channel(8);
        let runner = runner.clone();
        let serving = tokio::spawn(async move { runner.serve(Channel { incoming, outgoing }, timing).await });
        Self { sender, receiver, serving }
    }

    pub(crate) async fn greet(runner: &Runner, last_event: u64) -> (Self, Hello) {
        let mut link = Self::open(runner, Timing::default());
        let RunnerMessage::Hello(hello) = link.hear().await else { panic!("hello comes first") };
        link.say(HubMessage::Welcome { last_event }).await;
        (link, hello)
    }

    async fn hear(&mut self) -> RunnerMessage {
        timeout(SOON, self.receiver.recv()).await.unwrap().unwrap()
    }

    async fn say(&self, message: HubMessage) {
        self.sender.send(message).await.unwrap();
    }

    async fn event(&mut self) -> RunnerEvent {
        match self.hear().await {
            RunnerMessage::Event(event) => event,
            other => panic!("{other:?}"),
        }
    }

    /// The next event of this kind.
    pub(crate) async fn next(&mut self, kind: &str) -> RunnerEvent {
        loop {
            let event = self.event().await;
            if event.kind == kind {
                return event;
            }
        }
    }

    pub(crate) async fn command(&self, id: CommandId, kind: &str, data: &impl Serialize) {
        let data = serde_json::to_value(data).unwrap();
        self.say(HubMessage::Command(RunnerCommand { id, kind: kind.into(), data })).await;
    }

    async fn failure(&mut self, kind: &str, data: &impl Serialize) -> Value {
        self.command(CommandId::generate(), kind, data).await;
        self.next(COMMAND_FAILED).await.data["code"].clone()
    }

    async fn ended(self) -> Ended {
        timeout(SOON, self.serving).await.unwrap().unwrap().unwrap()
    }
}

fn start_turn(folder: &TempDir, text: &str) -> StartTurn {
    StartTurn {
        account: Account::First,
        turn: TurnId::generate(),
        agent: AgentId::generate(),
        harness: "fake".into(),
        workspace: WorkspaceId::generate(),
        folder: folder.path().to_str().unwrap().into(),
        session: None,
        fork_at: None,
        handover: false,
        settings: BTreeMap::new(),
        tools: Vec::new(),
        message: Input { id: EntryId::generate(), text: text.into(), files: Vec::new(), command: false },
        limits: Limits::full(RunsIn::Machine),
    }
}

#[tokio::test]
async fn it_tells_what_runs_and_which_agents_are_installed() {
    let home = TempDir::new().unwrap();
    let process = Process::start(setup(home.path(), ""));
    let (mut link, hello) = Link::greet(&process.runner, 0).await;
    assert_eq!(hello.newest_event, 0);
    let first = link.event().await;
    assert_eq!((first.seq, first.kind.as_str(), first.data), (1, RUNNING, json!({ "turns": [] })));
    let KnownHarnesses { harnesses } = link.next(HARNESSES).await.content().unwrap();
    let found: Vec<_> = harnesses.iter().filter(|one| one.installed).map(|one| one.name.as_str()).collect();
    assert_eq!(found, ["fake"]);
    let claude = harnesses.iter().find(|one| one.name == "claude").unwrap();
    assert_eq!(claude.sign_in.as_deref(), Some("claude auth login"));
}

#[tokio::test]
async fn a_repeated_command_is_done_once_and_events_are_kept_until_saved() {
    let home = TempDir::new().unwrap();
    let process = Process::start(setup(home.path(), ""));
    let (mut link, _) = Link::greet(&process.runner, 0).await;
    let (id, start) = (CommandId::generate(), start_turn(&home, "say one"));
    link.command(id, START_TURN, &start).await;
    link.command(id, START_TURN, &start).await;
    let done = link.next(COMMAND_DONE).await;
    assert_eq!(done.command, Some(id));
    let end = link.next(TURN_ENDED).await;
    link.command(id, START_TURN, &start).await;
    drop(link);

    // The hub has saved nothing, so it gets everything again, and the turn only once.
    let (mut link, hello) = Link::greet(&process.runner, 0).await;
    assert!(hello.newest_event >= end.seq);
    link.command(id, START_TURN, &start).await;
    let mut seen = Vec::new();
    while seen.len() < 8 {
        seen.push(link.event().await);
    }
    let numbers: Vec<_> = seen.iter().map(|event| event.seq).collect();
    assert_eq!(numbers, [1, 2, 3, 4, 5, 6, 7, 8]);
    assert_eq!(seen.iter().filter(|event| event.kind == COMMAND_DONE).count(), 1);
    assert_eq!(seen[7].kind, RUNNING, "after what happened before it");
    link.say(HubMessage::Ack { last_event: 8 }).await;
    drop(link);

    process.end().await;
    let process = Process::start(setup(home.path(), ""));
    let (mut link, after) = Link::greet(&process.runner, 8).await;
    assert_eq!(after.spool, hello.spool);
    assert!(link.event().await.seq > 8, "numbers are never used again");
}

#[tokio::test]
async fn a_running_turn_is_listed_after_reconnecting() {
    let home = TempDir::new().unwrap();
    let process = Process::start(setup(home.path(), ""));
    let (mut link, _) = Link::greet(&process.runner, 0).await;
    let start = start_turn(&home, "wait");
    link.command(CommandId::generate(), START_TURN, &start).await;
    let done = link.next(COMMAND_DONE).await;
    drop(link);
    let (mut link, _) = Link::greet(&process.runner, done.seq).await;
    let running: Running = link.next(RUNNING).await.content().unwrap();
    assert_eq!(running.turns, [start.turn]);
}

#[tokio::test]
async fn another_conversation_never_reuses_the_running_program() {
    let home = TempDir::new().unwrap();
    let process = Process::start(setup(home.path(), ""));
    let (mut link, _) = Link::greet(&process.runner, 0).await;
    let first = start_turn(&home, "say hi");
    link.command(CommandId::generate(), START_TURN, &first).await;
    link.next(TURN_ENDED).await;
    let other = StartTurn { turn: TurnId::generate(), session: Some("unknown".into()), ..first };
    assert_eq!(link.failure(START_TURN, &other).await, "session_lost");
}

#[tokio::test]
async fn agents_pause_while_too_much_waits_for_the_hub() {
    let home = TempDir::new().unwrap();
    let process = Process::start(Setup { max_buffer: 1000, ..setup(home.path(), "") });
    let (mut link, _) = Link::greet(&process.runner, 0).await;
    link.command(CommandId::generate(), START_TURN, &start_turn(&home, "flood 200000")).await;
    let quiet = Duration::from_millis(500);
    let mut last_event = 0;
    while let Ok(message) = timeout(quiet, link.hear()).await {
        let RunnerMessage::Event(event) = message else { panic!("{message:?}") };
        assert_ne!(event.kind, TURN_ENDED, "it should wait");
        last_event = event.seq;
    }
    loop {
        link.say(HubMessage::Ack { last_event }).await;
        let event = link.event().await;
        last_event = event.seq;
        if event.kind == TURN_ENDED {
            break;
        }
    }
}

#[tokio::test]
async fn commands_that_make_no_sense_fail_with_a_reason() {
    let home = TempDir::new().unwrap();
    let process = Process::start(setup(home.path(), ""));
    let (mut link, _) = Link::greet(&process.runner, 0).await;
    let turn = TurnId::generate();
    let message = Input { id: EntryId::generate(), text: "hi".into(), files: Vec::new(), command: false };
    assert_eq!(link.failure(STOP_TURN, &StopTurn { turn }).await, "turn_not_running");
    assert_eq!(link.failure(SEND_INPUT, &SendInput { turn, message }).await, "turn_not_running");
    assert_eq!(link.failure(START_TURN, &json!({})).await, "invalid_command");
    assert_eq!(link.failure("dance", &json!({})).await, "unknown_command");
}

#[tokio::test]
async fn a_repository_with_only_an_address_is_downloaded_once() {
    let home = TempDir::new().unwrap();
    let origin = repository(home.path().join("origin")).await;
    let process = Process::start(setup(home.path(), ""));
    let (mut link, _) = Link::greet(&process.runner, 0).await;
    let id = RepositoryId::generate();
    let source = RepositorySource {
        id,
        url: Some(origin.to_str().unwrap().into()),
        folder: Some("/not/on/this/machine".into()),
        without_fetch: false,
    };
    let commands: Vec<_> = (0..3).map(|_| CommandId::generate()).collect();
    for (number, command) in commands.iter().enumerate() {
        let prepare = PrepareWorkspace {
            workspace: WorkspaceId::generate(),
            repository: Some(source.clone()),
            line: Some(format!("line-{number}")),
            base: None,
            from: None,
            direct: false,
            copy: None,
            restore: None,
        };
        link.command(*command, PREPARE_WORKSPACE, &prepare).await;
    }
    for _ in commands {
        let event = link.next(COMMAND_DONE).await;
        let prepared: WorkspacePrepared = event.content().unwrap();
        assert!(tokio::fs::try_exists(PathBuf::from(prepared.folder).join("a.txt")).await.unwrap());
    }
}

#[tokio::test]
async fn a_line_is_told_again_only_if_it_changed() {
    let home = TempDir::new().unwrap();
    let folder = repository(home.path().join("app")).await;
    let process = Process::start(setup(home.path(), ""));
    let (mut link, _) = Link::greet(&process.runner, 0).await;
    let source = RepositorySource {
        id: RepositoryId::generate(),
        url: None,
        folder: folder.to_str().map(Into::into),
        without_fetch: false,
    };
    let (workspace, repository) = (WorkspaceId::generate(), Some(source));
    let prepare = PrepareWorkspace {
        workspace,
        repository,
        line: None,
        base: None,
        from: None,
        direct: true,
        copy: None,
        restore: None,
    };
    link.command(CommandId::generate(), PREPARE_WORKSPACE, &prepare).await;
    let first: WorkspaceLine = link.next(WORKSPACE_LINE).await.content().unwrap();
    assert_eq!((first.workspace, first.line.as_deref()), (workspace, Some("main")));
    let done = link.next(COMMAND_DONE).await;
    drop(link);
    process.end().await;

    let process = Process::start(setup(home.path(), ""));
    let (mut link, _) = Link::greet(&process.runner, done.seq).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    git(&folder, &["branch", "-m", "new"]).await;
    let next: WorkspaceLine = link.next(WORKSPACE_LINE).await.content().unwrap();
    assert_eq!(next.line.as_deref(), Some("new"));
}

#[tokio::test]
async fn it_notices_when_the_hub_is_gone_or_refuses() {
    let home = TempDir::new().unwrap();
    let process = Process::start(setup(home.path(), ""));
    let short = Timing { patience: SOON, silence: Duration::from_millis(100) };
    let mut link = Link::open(&process.runner, short);
    link.hear().await;
    link.say(HubMessage::Welcome { last_event: 0 }).await;
    assert_eq!(link.ended().await, Ended::Silent);

    let mut link = Link::open(&process.runner, Timing::default());
    link.hear().await;
    link.say(HubMessage::Refused { code: "old".into(), message: "Update.".into() }).await;
    assert_eq!(link.ended().await, Ended::Refused { code: "old".into(), message: "Update.".into() });

    let (mut link, _) = Link::greet(&process.runner, 0).await;
    link.say(HubMessage::Ping).await;
    while link.hear().await != RunnerMessage::Pong {}
    let Link { sender, receiver, serving } = link;
    drop((sender, receiver));
    assert_eq!(timeout(SOON, serving).await.unwrap().unwrap().unwrap(), Ended::Closed);
}

#[tokio::test]
async fn two_runners_cannot_share_a_folder() {
    let home = TempDir::new().unwrap();
    let _process = Process::start(setup(home.path(), ""));
    let again = tokio::task::spawn_blocking({
        let setup = setup(home.path(), "");
        move || Runner::open(setup).map(drop)
    });
    assert!(format!("{:#}", again.await.unwrap().unwrap_err()).contains("another runner"));
}

#[tokio::test]
async fn a_program_starts_only_when_the_hub_knows_its_token() {
    let home = TempDir::new().unwrap();
    let process = Process::start(Setup {
        tools_url: Some("http://127.0.0.1:1/v1/mcp".into()),
        ..setup(home.path(), "")
    });
    let (mut link, _) = Link::greet(&process.runner, 0).await;
    for is_stopped in [true, false] {
        let start = StartTurn { tools: vec!["knock".into()], ..start_turn(&home, "say x") };
        let command = CommandId::generate();
        link.command(command, START_TURN, &start).await;
        let told = link.next(AGENT_TOKEN).await;
        assert_eq!(told.data["agent"], json!(start.agent));
        assert_eq!(told.data["hash"].as_str().unwrap().len(), 64, "not the token itself");
        // It would have started long before this.
        let early = timeout(Duration::from_millis(300), link.next(COMMAND_DONE)).await;
        assert!(early.is_err(), "{early:?}");
        if is_stopped {
            link.command(CommandId::generate(), STOP_TURN, &StopTurn { turn: start.turn }).await;
            assert_eq!(link.next(COMMAND_FAILED).await.data["code"], "stopped", "stopping never waits");
        } else {
            link.say(HubMessage::Ack { last_event: told.seq }).await;
            assert_eq!(link.next(COMMAND_DONE).await.command, Some(command));
        }
    }
}

#[tokio::test]
async fn nothing_runs_with_fewer_limits_than_asked_for() {
    let home = TempDir::new().unwrap();
    let process = Process::start(setup(home.path(), ""));
    let (mut link, _) = Link::greet(&process.runner, 0).await;
    let limits = Limits::default();
    let ask = Ask {
        account: Account::First,
        harness: "fake".into(),
        model: None,
        text: "say x".into(),
        limits: limits.clone(),
    };
    link.command(CommandId::generate(), ASK, &ask).await;
    link.command(CommandId::generate(), START_TURN, &StartTurn { limits, ..start_turn(&home, "say x") })
        .await;
    for _ in 0..2 {
        let refused: Failure = link.next(COMMAND_FAILED).await.content().unwrap();
        assert_eq!(refused.code, "limits_unavailable");
    }
}
