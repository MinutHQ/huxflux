//! What agents and terminals leave running, as the system says it. All of these are real programs.
#![cfg(unix)]

use std::time::Duration;

use huxflux_kernel::{AgentId, Result, TerminalId, WorkspaceId};
use huxflux_protocol::{
    CLOSE_TERMINAL, LIST_PROCESSES, Limits, ListProcesses, OPEN_TERMINAL, OpenPort, OpenTerminal, PortReach,
    RunningProcess, RunsIn, STOP_PROCESS, StartedBy, StopProcess, Terminal, TerminalPlace, TerminalSize,
    WRITE_TERMINAL, WriteTerminal,
};
use huxflux_runner::Setup;
use huxflux_testkit::Port;
use huxflux_workspaces::WorkspaceState;
use tokio::time::{sleep, timeout};

use crate::{
    limits::{limited, said},
    support::{Choice, FULL, LIMITED, Machine, SOON, limit, remove, wait_while, workspace_of},
};

pub(crate) fn server(port: u16) -> String {
    format!("python3 -u -m http.server {port} --bind 127.0.0.1")
}

pub(crate) fn in_background(command: &str) -> String {
    format!("shell {command} >/dev/null 2>&1 &")
}

pub(crate) struct Place {
    pub(crate) machine: Machine,
}

impl Place {
    /// Its agents have the limits of a restricted process, or none.
    pub(crate) async fn new(choice: Choice, change: impl FnOnce(&mut Setup)) -> Self {
        let machine = limited(change).await;
        limit(&machine.hub, choice).await;
        Self { machine }
    }

    pub(crate) async fn ask<T: serde::de::DeserializeOwned>(
        &self,
        kind: &'static str,
        content: &(impl serde::Serialize + Sync),
    ) -> Result<T> {
        self.machine.hub.live.ask(self.machine.id, kind, content, SOON).await
    }

    pub(crate) async fn all(&self) -> Vec<RunningProcess> {
        self.ask(LIST_PROCESSES, &ListProcesses::default()).await.unwrap()
    }

    pub(crate) async fn of(&self, agent: AgentId) -> Vec<RunningProcess> {
        let workspace = Some(self.workspace(agent).await);
        self.ask(LIST_PROCESSES, &ListProcesses { workspace }).await.unwrap()
    }

    pub(crate) async fn until(
        &self,
        agent: AgentId,
        wanted: impl Fn(&[RunningProcess]) -> bool,
    ) -> Vec<RunningProcess> {
        let mut last = Vec::new();
        let waiting = async {
            loop {
                last = self.of(agent).await;
                if wanted(&last) {
                    return;
                }
                sleep(Duration::from_millis(10)).await;
            }
        };
        let result = timeout(SOON, waiting).await;
        assert!(result.is_ok(), "{last:?}\n{}", last.iter().map(what_it_does).collect::<String>());
        last
    }

    pub(crate) async fn until_serving(&self, agent: AgentId, port: u16) -> RunningProcess {
        let is_there = |found: &[RunningProcess]| found.iter().any(|one| serves(one, port));
        let found = self.until(agent, is_there).await;
        found.into_iter().find(|one| serves(one, port)).unwrap()
    }

    pub(crate) async fn stop(&self, workspace: WorkspaceId, process: &RunningProcess) -> Result<()> {
        self.ask(STOP_PROCESS, &StopProcess { workspace, process: process.id.clone() }).await
    }

    pub(crate) async fn workspace(&self, agent: AgentId) -> WorkspaceId {
        workspace_of(&self.machine, agent).await.id
    }

    pub(crate) async fn terminal(&self, agent: AgentId, limits: Limits, text: &str) -> TerminalPlace {
        let workspace = wait_while(&self.machine, agent, WorkspaceState::Preparing).await.id;
        let id = TerminalId::generate();
        let size = TerminalSize { columns: 80, rows: 24 };
        self.ask::<Terminal>(OPEN_TERMINAL, &OpenTerminal { id, workspace, limits, size }).await.unwrap();
        let place = TerminalPlace { workspace, terminal: id };
        self.ask::<()>(WRITE_TERMINAL, &WriteTerminal { place, text: format!("{text}\r") }).await.unwrap();
        place
    }
}

/// What holds a program up can only be seen where the test runs.
fn what_it_does(one: &RunningProcess) -> String {
    let pid = u32::from_str_radix(one.id.split_once('-').unwrap().1, 16).unwrap();
    let script = format!(
        "ps -o pid,ppid,pgid,tpgid,stat,time,command -p {pid}; ls -l /proc/{pid}/fd || lsof -nP -p {pid} | tail -12
         sample {pid} 1 -mayDie | grep -A 40 'Call graph'"
    );
    #[expect(clippy::disallowed_methods, reason = "a test may wait for it")]
    let shown = std::process::Command::new("sh").args(["-c", &script]).output().unwrap();
    String::from_utf8_lossy(&shown.stdout).into_owned()
}

fn serves(one: &RunningProcess, port: u16) -> bool {
    one.ports.iter().any(|open| open.port == port)
}

/// Its parent, and whether it still runs. Empty once it is gone.
pub(crate) fn state(pid: &str) -> (String, bool) {
    #[expect(clippy::disallowed_methods, reason = "a test may wait for it")]
    let shown = std::process::Command::new("ps").args(["-o", "ppid=,stat=", "-p", pid]).output().unwrap();
    let shown = String::from_utf8(shown.stdout).unwrap();
    let Some((parent, state)) = shown.trim().split_once(' ') else { return (String::new(), false) };
    (parent.to_owned(), !state.trim().starts_with('Z'))
}

pub(crate) fn runs(pid: &str) -> bool {
    state(pid).1
}

/// Lets go of everything that leads back to who started it, except for its variables. The first process waits for that,
/// because a terminal that closes ends what it still has.
fn detached(command: &str) -> String {
    format!("perl -MPOSIX=setsid -e 'if (fork) {{ sleep 1; exit }} setsid; exec @ARGV' {command}")
}

/// The agent's own program, as the computer sees it.
async fn program_of(place: &Place, agent: AgentId, server: &RunningProcess) -> String {
    let limited = server.ports[0].reach == PortReach::Closed;
    if !limited {
        let said = said(&place.machine, agent, "shell echo $PPID").await;
        return said.lines().next().unwrap().to_owned();
    }
    let pid = u32::from_str_radix(server.id.split_once('-').unwrap().1, 16).unwrap();
    pid.to_string()
}

async fn stays_while_its_server_listens(choice: Choice) {
    let place = Place::new(choice, |setup| setup.idle = Duration::from_millis(300)).await;
    let agent = place.machine.agent().await;
    let held = Port::hold();
    let port = held.address.port();
    said(&place.machine, agent, &in_background(&server(port))).await;
    let server = place.until_serving(agent, port).await;
    let program = program_of(&place, agent, &server).await;
    // Several times as long as it may be idle.
    sleep(Duration::from_secs(2)).await;
    let serving = place.of(agent).await.iter().any(|one| one.id == server.id);
    assert_eq!((runs(&program), serving), (true, true), "its own program, and its server");

    place.stop(server.workspace, &server).await.unwrap();
    let waiting = async {
        while runs(&program) {
            sleep(Duration::from_millis(10)).await;
        }
    };
    assert!(timeout(SOON, waiting).await.is_ok(), "nothing holds it any more");
}

#[tokio::test]
async fn an_idle_agent_stays_while_its_server_listens() {
    stays_while_its_server_listens(FULL).await;
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn an_idle_agent_with_limits_stays_while_its_server_listens() {
    stays_while_its_server_listens(LIMITED).await;
}

#[tokio::test]
async fn a_server_is_listed_with_its_agent_and_clients_hear_of_it() {
    let place = Place::new(FULL, |_| {}).await;
    let (agent, other) = (place.machine.agent().await, place.machine.agent().await);
    said(&place.machine, agent, "shell true").await;
    said(&place.machine, other, "shell true").await;
    assert_eq!(place.all().await, [], "agents that rest are no programs of their own");
    let topic = format!("workspace:{}", place.workspace(agent).await);
    let news = async || {
        let events = place.machine.hub.events_about(&topic).await;
        events.iter().filter(|kind| *kind == "workspace.processes_changed").count()
    };
    let held = Port::hold();
    let port = held.address.port();
    said(&place.machine, agent, &in_background(&server(port))).await;
    let shown = place.until_serving(agent, port).await;
    let all: Vec<_> = place.all().await.into_iter().map(|one| one.id).collect();
    assert_eq!(all, std::slice::from_ref(&shown.id));
    assert_eq!((shown.started_by, shown.terminal), (StartedBy::Agent, None));
    assert_eq!(shown.name, format!("http.server {port}"));
    assert_eq!(shown.ports, [OpenPort { port, reach: PortReach::ThisComputer }]);
    let until_news = async |count| {
        while news().await < count {
            sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(Duration::from_secs(2), until_news(1)).await.expect("within two seconds");

    let elsewhere = place.stop(place.workspace(other).await, &shown).await.unwrap_err();
    assert_eq!(elsewhere.code(), "process_not_found");
    assert_eq!(place.of(agent).await.len(), 1);
    place.stop(shown.workspace, &shown).await.unwrap();
    assert_eq!(place.all().await, []);
    timeout(Duration::from_secs(2), until_news(2)).await.expect("within two seconds");
    assert_eq!(place.stop(shown.workspace, &shown).await.unwrap_err().code(), "process_not_found");
}

#[tokio::test]
async fn a_server_in_a_terminal_leads_back_to_the_terminal() {
    let place = Place::new(FULL, |_| {}).await;
    let agent = place.machine.agent().await;
    let held = Port::hold();
    let port = held.address.port();
    for limits in [Limits::full(RunsIn::Machine), Limits::default()] {
        let is_limited = (limits.runs_in, limits.level) == LIMITED;
        if is_limited && cfg!(target_os = "macos") {
            // Nothing in there can be a server yet.
            continue;
        }
        let terminal = place.terminal(agent, limits, "true").await;
        sleep(Duration::from_millis(300)).await;
        assert_eq!(place.all().await, [], "a shell that waits is no program");
        let text = format!("{}\r", server(port));
        place.ask::<()>(WRITE_TERMINAL, &WriteTerminal { place: terminal, text }).await.unwrap();
        let shown = place.until_serving(agent, port).await;
        assert_eq!((shown.started_by, shown.terminal), (StartedBy::Terminal, Some(terminal.terminal)));
        let reach = if is_limited { PortReach::Closed } else { PortReach::ThisComputer };
        assert_eq!(shown.ports, [OpenPort { port, reach }]);
        place.ask::<()>(CLOSE_TERMINAL, &terminal).await.unwrap();
        place.until(agent, <[_]>::is_empty).await;
    }
}

#[tokio::test]
async fn what_outlives_its_terminal_can_still_be_found() {
    let place = Place::new(FULL, |_| {}).await;
    let agent = place.machine.agent().await;
    let held = Port::hold();
    let port = held.address.port();
    let text = format!("{}; exit", detached(&server(port)));
    place.terminal(agent, Limits::full(RunsIn::Machine), &text).await;
    place.until(agent, |found| found.iter().any(|one| serves(one, port) && one.terminal.is_none())).await;
    let shown = place.until_serving(agent, port).await;
    place.stop(shown.workspace, &shown).await.unwrap();
    assert_eq!(place.all().await, []);
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn agents_with_limits_have_the_same_port_and_can_not_name_another() {
    let place = Place::new(LIMITED, |_| {}).await;
    let (one, two) = (place.machine.agent().await, place.machine.agent().await);
    let mark = said(&place.machine, one, "shell printenv HUXFLUX_STARTED_BY").await;
    let mark = mark.lines().next().unwrap();
    said(&place.machine, one, &in_background(&server(3000))).await;
    let forged = format!("setsid env HUXFLUX_STARTED_BY={mark} {}", server(3000));
    said(&place.machine, two, &in_background(&forged)).await;
    let (first, second) = (place.until_serving(one, 3000).await, place.until_serving(two, 3000).await);
    assert_eq!((place.of(one).await.len(), place.of(two).await.len()), (1, 1));
    assert_eq!(second.ports, [OpenPort { port: 3000, reach: PortReach::Closed }]);
    place.stop(second.workspace, &second).await.unwrap();
    assert_eq!(place.all().await.iter().map(|one| &one.id).collect::<Vec<_>>(), [&first.id]);
}

#[tokio::test]
async fn what_runs_ends_with_its_workspace() {
    let place = Place::new(FULL, |_| {}).await;
    let (agent, other) = (place.machine.agent().await, place.machine.agent().await);
    let held = [Port::hold(), Port::hold()];
    let ports = held.each_ref().map(|held| held.address.port());
    for (agent, port) in [agent, other].into_iter().zip(ports) {
        said(&place.machine, agent, &in_background(&detached(&server(port)))).await;
        place.until_serving(agent, port).await;
    }
    remove(&place.machine, agent, true).await;
    let waiting = async {
        while place.all().await.len() > 1 {
            sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(SOON, waiting).await.unwrap();
    let left = place.until_serving(other, ports[1]).await;
    place.stop(left.workspace, &left).await.unwrap();
}
