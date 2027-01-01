use std::{path::PathBuf, time::Duration};

use base64::{Engine, engine::general_purpose::STANDARD};
use huxflux_kernel::{AgentId, Result, TerminalId, WorkspaceId};
use huxflux_protocol::{
    CLOSE_TERMINAL, LIST_TERMINALS, Limits, ListTerminals, OPEN_TERMINAL, OpenTerminal, READ_TERMINAL,
    RESIZE_TERMINAL, ReadTerminal, ResizeTerminal, RunsIn, Terminal, TerminalEnd, TerminalOutput,
    TerminalPlace, TerminalRuns, TerminalSize, WRITE_TERMINAL, WriteTerminal,
};
use huxflux_workspaces::WorkspaceState;
use tokio::{
    fs,
    time::{sleep, timeout},
};

use crate::{
    gates::until_gone,
    limits::limited,
    support::{HIDDEN, Machine, SOON, remove, wait_while},
};

struct Place {
    machine: Machine,
    agent: AgentId,
    workspace: WorkspaceId,
    folder: PathBuf,
}

async fn place_on(machine: Machine) -> Place {
    let agent = machine.agent().await;
    let workspace = wait_while(&machine, agent, WorkspaceState::Preparing).await;
    Place { machine, agent, workspace: workspace.id, folder: workspace.folder.unwrap().into() }
}

async fn place() -> Place {
    place_on(Machine::start("", |_| {}).await).await
}

const SIZE: TerminalSize = TerminalSize { columns: 80, rows: 24 };

impl Place {
    async fn ask<T: serde::de::DeserializeOwned>(
        &self,
        kind: &'static str,
        content: &(impl serde::Serialize + Sync),
    ) -> Result<T> {
        self.machine.hub.live.ask(self.machine.id, kind, content, SOON).await
    }

    async fn open_with(&self, limits: Limits) -> Result<Terminal> {
        let id = TerminalId::generate();
        let new = OpenTerminal { id, workspace: self.workspace, script: None, limits, size: SIZE };
        self.ask(OPEN_TERMINAL, &new).await
    }

    async fn open(&self) -> TerminalId {
        self.open_with(Limits::full(RunsIn::Machine)).await.unwrap().id
    }

    fn at(&self, terminal: TerminalId) -> TerminalPlace {
        TerminalPlace { workspace: Some(self.workspace), terminal }
    }

    async fn write(&self, terminal: TerminalId, text: &str) -> Result<()> {
        let content = WriteTerminal { place: self.at(terminal), text: text.into() };
        self.ask(WRITE_TERMINAL, &content).await
    }

    async fn read(&self, terminal: TerminalId, after: u64) -> Result<TerminalOutput> {
        self.ask(READ_TERMINAL, &ReadTerminal { place: self.at(terminal), after, wait_ms: 1000 }).await
    }

    /// Everything from `after` until it has `wanted` or the terminal ended.
    async fn until(&self, terminal: TerminalId, after: u64, wanted: &str) -> (u64, String) {
        let (mut known, mut content) = (after, Vec::new());
        let waiting = async {
            loop {
                let output = self.read(terminal, known).await.unwrap();
                let piece = STANDARD.decode(output.base64).unwrap();
                known = output.from + piece.len() as u64;
                content.extend(piece);
                if output.ended.is_some() || String::from_utf8_lossy(&content).contains(wanted) {
                    return;
                }
            }
        };
        let result = timeout(SOON, waiting).await;
        let text = String::from_utf8_lossy(&content).into_owned();
        assert!(result.is_ok() && text.contains(wanted), "{wanted} isn't in {text:?}");
        (known, text)
    }

    async fn ended(&self, terminal: TerminalId) -> TerminalEnd {
        let waiting = async {
            loop {
                let output = self.read(terminal, u64::MAX).await.unwrap();
                if let Some(ended) = output.ended {
                    return ended;
                }
                sleep(Duration::from_millis(5)).await;
            }
        };
        timeout(SOON, waiting).await.unwrap()
    }

    async fn list(&self) -> Vec<Terminal> {
        self.ask(LIST_TERMINALS, &ListTerminals { workspace: Some(self.workspace) }).await.unwrap()
    }

    /// The process of the shell.
    async fn shell(&self, terminal: TerminalId) -> String {
        self.write(terminal, "echo shell$((1 + 1))=$$.\r").await.unwrap();
        let start = "shell2=";
        let mut text = self.until(terminal, 0, start).await.1;
        while !text.split_once(start).unwrap().1.contains('.') {
            text = self.until(terminal, 0, start).await.1;
        }
        text.split_once(start).unwrap().1.split_once('.').unwrap().0.to_owned()
    }

    async fn close(&self, terminal: TerminalId) {
        self.ask::<()>(CLOSE_TERMINAL, &self.at(terminal)).await.unwrap();
    }
}

/// Says it when it has the keyboard already, or the shell itself would get what is typed.
const WAITS: &str = "sh -c 'echo begin$((1 + 1)); exec sleep 300'\r";

fn code<T>(result: Result<T>) -> &'static str {
    result.err().map_or("worked", |error| error.code())
}

#[tokio::test]
async fn a_shell_runs_in_the_workspace_and_can_be_read_again() {
    let place = place().await;
    let id = place.open().await;
    place.write(id, "pwd; echo one$((1 + 1))\r").await.unwrap();
    let (known, text) = place.until(id, 0, "one2").await;
    assert!(text.contains(place.folder.to_str().unwrap()), "{text}");
    place.write(id, "echo three$((1 + 1))\r").await.unwrap();
    let (_, news) = place.until(id, known, "three2").await;
    assert!(!news.contains("one2"), "only what is new: {news}");
    let (_, all) = place.until(id, 0, "three2").await;
    assert!(all.starts_with(&text), "somebody else gets everything");
}

#[tokio::test]
async fn it_is_a_real_terminal_with_a_size_and_keys() {
    let place = place().await;
    let id = place.open().await;
    place
        .write(id, "test -t 0 && echo real$((1 + 1)); sh -c 'while stty size; do sleep 0.02; done'\r")
        .await
        .unwrap();
    place.until(id, 0, "24 80").await;
    let size = TerminalSize { columns: 100, rows: 30 };
    place.ask::<()>(RESIZE_TERMINAL, &ResizeTerminal { place: place.at(id), size }).await.unwrap();
    // Asked by a program that runs, because a shell that just shows its prompt can put the old size back.
    // It's one program, because a shell that starts one after another can miss Ctrl-C in between.
    place.until(id, 0, "30 100").await;
    place.write(id, "\u{3}").await.unwrap();
    assert_eq!(place.list().await[0].size, size);
    place.write(id, WAITS).await.unwrap();
    place.until(id, 0, "begin2").await;
    place.write(id, "\u{3}").await.unwrap();
    place.write(id, "echo after$((1 + 1))\r").await.unwrap();
    place.until(id, 0, "after2").await;
}

#[tokio::test]
async fn it_goes_on_while_the_hub_is_away() {
    let mut place = place().await;
    let id = place.open().await;
    place
        .write(id, "echo before$((1 + 1)); while ! test -f go; do sleep 0.01; done; echo away$((1 + 1))\r")
        .await
        .unwrap();
    let (known, _) = place.until(id, 0, "before2").await;
    place.machine.cut().await;
    fs::write(place.folder.join("go"), "").await.unwrap();
    place.machine.reconnect();
    let back = async {
        while code(place.read(id, 0).await) != "worked" {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, back).await.unwrap();
    let (_, news) = place.until(id, known, "away2").await;
    assert!(!news.contains("before2"), "{news}");
}

#[tokio::test]
async fn it_says_how_it_ended_after_everything_was_read() {
    let place = place().await;
    let id = place.open().await;
    place.write(id, "echo last$((1 + 1)); exit 7\r").await.unwrap();
    place.until(id, 0, "last2").await;
    assert_eq!(place.ended(id).await, TerminalEnd { exit: Some(7) });
    assert_eq!(place.list().await[0].ended, Some(TerminalEnd { exit: Some(7) }));
    assert_eq!(code(place.write(id, "x").await), "terminal_ended");
    place.until(id, 0, "last2").await;
    place.close(id).await;
    assert_eq!(place.list().await, []);
    assert_eq!(code(place.read(id, 0).await), "terminal_not_found");
}

#[tokio::test]
async fn a_flood_keeps_only_the_end_and_says_so() {
    let place = place().await;
    let id = place.open().await;
    place
        .write(id, "yes 0123456789 | head -c 5000000; echo; echo end$((1 + 1)); touch done\r")
        .await
        .unwrap();
    // Only looked at later, as by an app that was closed.
    let done = async {
        while !place.folder.join("done").exists() {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, done).await.unwrap();
    let output = place.read(id, 0).await.unwrap();
    assert!(output.from > 3_000_000, "{}", output.from);
    place.until(id, output.from, "end2").await;
}

#[tokio::test]
async fn closing_one_ends_what_runs_in_it() {
    let place = place().await;
    let id = place.open().await;
    // It ignores what a closing terminal says.
    place.write(id, "trap '' HUP\r").await.unwrap();
    let shell = place.shell(id).await;
    place.close(id).await;
    until_gone(&shell).await;
}

#[tokio::test]
async fn terminals_end_with_their_workspace_or_the_runner() {
    let mut place = place().await;
    let id = place.open().await;
    let shell = place.shell(id).await;
    let removed = remove(&place.machine, place.agent, true).await;
    assert_eq!(removed.state, WorkspaceState::Removed, "{:?}", removed.failure);
    until_gone(&shell).await;
    assert!(!place.folder.exists());
    assert_eq!(code(place.open_with(Limits::full(RunsIn::Machine)).await), "workspace_missing");
    place.machine.shut_down().await;
}

#[tokio::test]
async fn there_can_not_be_too_many() {
    let place = place().await;
    let mut all = Vec::new();
    for _ in 0..10 {
        all.push(place.open().await);
    }
    assert_eq!(code(place.open_with(Limits::full(RunsIn::Machine)).await), "too_many_terminals");
    place.write(all[3], "exit\r").await.unwrap();
    place.ended(all[3]).await;
    let new = place.open().await;
    let list: Vec<_> = place.list().await.into_iter().map(|terminal| terminal.id).collect();
    all.remove(3);
    all.push(new);
    assert_eq!(list, all, "one that has ended makes room");
}

#[tokio::test]
async fn asking_again_with_the_same_id_opens_one() {
    let place = place().await;
    let new = OpenTerminal {
        id: TerminalId::generate(),
        workspace: place.workspace,
        script: None,
        limits: Limits::full(RunsIn::Machine),
        size: SIZE,
    };
    let (first, second) =
        tokio::join!(place.ask::<Terminal>(OPEN_TERMINAL, &new), place.ask::<Terminal>(OPEN_TERMINAL, &new));
    assert_eq!(first.unwrap(), second.unwrap());
    assert_eq!(place.list().await.len(), 1);
    let elsewhere = TerminalPlace { workspace: Some(WorkspaceId::generate()), terminal: new.id };
    let read = ReadTerminal { place: elsewhere, after: 0, wait_ms: 0 };
    assert_eq!(code(place.ask::<TerminalOutput>(READ_TERMINAL, &read).await), "terminal_not_found");
}

#[tokio::test]
async fn limits_that_do_not_work_are_never_left_out() {
    let place = place().await;
    assert_eq!(code(place.open_with(Limits::default()).await), "limits_unavailable");
    assert_eq!(place.list().await, []);
}

/// What an agent left in a script does no more than the agent could, unless the user chose otherwise.
#[tokio::test]
async fn a_terminal_has_the_limits_of_the_agent() {
    let place = place_on(limited(|_| {}).await).await;
    let secret = place.machine.files.path().join("secret");
    let look = format!("cat {}; echo looked$((1 + 1))\r", secret.display());

    let id = place.open_with(Limits::default()).await.unwrap().id;
    place.write(id, &look).await.unwrap();
    let (_, text) = place.until(id, 0, "looked2").await;
    assert!(text.contains(HIDDEN) && !text.contains("the-users-secret"), "{text}");
    place.write(id, "echo x > made; stty size\r").await.unwrap();
    place.write(id, WAITS).await.unwrap();
    let (_, text) = place.until(id, 0, "begin2").await;
    assert!(text.contains("24 80") && !text.contains("no job control"), "{text}");
    assert!(place.folder.join("made").exists());
    place.write(id, "\u{3}").await.unwrap();
    place.write(id, "echo after$((1 + 1)); exit 3\r").await.unwrap();
    place.until(id, 0, "after2").await;
    assert_eq!(place.ended(id).await, TerminalEnd { exit: Some(3) });

    let id = place.open().await;
    place.write(id, &look).await.unwrap();
    assert!(place.until(id, 0, "looked2").await.1.contains("the-users-secret"));
    let limited: Vec<_> = place.list().await.iter().map(|terminal| terminal.limited).collect();
    assert_eq!(limited, [true, false]);
}

/// Unlike one without limits, where a program can choose to stay, such as with `nohup`.
#[tokio::test]
async fn closing_one_with_limits_ends_everything() {
    let place = place_on(limited(|_| {}).await).await;
    let id = place.open_with(Limits::default()).await.unwrap().id;
    let stays = "(trap '' HUP; while true; do date +%s%N > beat; sleep 0.01; done) & echo on$((1 + 1))\r";
    place.write(id, stays).await.unwrap();
    place.until(id, 0, "on2").await;
    place.close(id).await;
    let beat = async || fs::read_to_string(place.folder.join("beat")).await.unwrap_or_default();
    let quiet = async {
        let mut last = beat().await;
        loop {
            sleep(Duration::from_millis(200)).await;
            let now = beat().await;
            if now == last {
                return;
            }
            last = now;
        }
    };
    timeout(SOON, quiet).await.unwrap();
}

#[tokio::test]
async fn a_run_script_runs_in_the_folder_until_its_terminal_is_closed() {
    let place = place().await;
    let (id, limits) = (TerminalId::generate(), Limits::full(RunsIn::Machine));
    let script = Some("echo in $(pwd); exec sleep 1000".into());
    let new = OpenTerminal { id, workspace: place.workspace, script, limits, size: SIZE };
    let opened: Terminal = place.ask(OPEN_TERMINAL, &new).await.unwrap();
    assert_eq!((opened.runs, opened.title.as_str()), (TerminalRuns::RunScript, "Run"));
    place.until(id, 0, &format!("in {}", place.folder.display())).await;
    let shell = place.open().await;
    let all: Vec<_> = place.list().await.iter().map(|one| (one.id, one.runs)).collect();
    assert_eq!(all, [(id, TerminalRuns::RunScript), (shell, TerminalRuns::Shell)]);
    place.ask::<()>(CLOSE_TERMINAL, &place.at(id)).await.unwrap();
    assert_eq!(place.list().await.len(), 1);
}
