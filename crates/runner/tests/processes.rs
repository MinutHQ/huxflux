//! What agents and terminals leave running, as the system says it. All of these are real programs.
#![cfg(target_os = "linux")]

use std::time::Duration;

use huxflux_kernel::{AgentId, Result, TerminalId, WorkspaceId};
use huxflux_protocol::{
    CLOSE_TERMINAL, Isolation, LIST_PROCESSES, Limits, ListProcesses, OPEN_TERMINAL, OpenPort, OpenTerminal,
    PortReach, RunningProcess, STOP_PROCESS, StartedBy, StopProcess, Terminal, TerminalPlace, TerminalSize,
    WRITE_TERMINAL, WriteTerminal,
};
use huxflux_runner::Setup;
use huxflux_testkit::Port;
use huxflux_workspaces::WorkspaceState;
use tokio::time::{sleep, timeout};

use crate::{
    limits::{limited, said},
    support::{Machine, SOON, limit, remove, wait_while, workspace_of},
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
    pub(crate) async fn new(isolation: Isolation, change: impl FnOnce(&mut Setup)) -> Self {
        let machine = limited(change).await;
        limit(&machine.hub, isolation).await;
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
        assert!(result.is_ok(), "{last:?}");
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

fn serves(one: &RunningProcess, port: u16) -> bool {
    one.ports.iter().any(|open| open.port == port)
}

pub(crate) fn runs(pid: &str) -> bool {
    #[expect(clippy::disallowed_methods, reason = "the system makes this file up in memory")]
    let state = std::fs::read_to_string(format!("/proc/{pid}/stat")).unwrap_or_default();
    state.rsplit_once(") ").is_some_and(|(_, rest)| !rest.starts_with('Z'))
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

async fn stays_while_its_server_listens(isolation: Isolation) {
    let place = Place::new(isolation, |setup| setup.idle = Duration::from_millis(300)).await;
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
    stays_while_its_server_listens(Isolation::AsYou).await;
}

#[tokio::test]
async fn an_idle_agent_with_limits_stays_while_its_server_listens() {
    stays_while_its_server_listens(Isolation::Restricted).await;
}

#[tokio::test]
async fn a_server_is_listed_with_its_agent_and_clients_hear_of_it() {
    let place = Place::new(Isolation::AsYou, |_| {}).await;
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
    let place = Place::new(Isolation::AsYou, |_| {}).await;
    let agent = place.machine.agent().await;
    let held = Port::hold();
    let port = held.address.port();
    for limits in [Limits::as_you(), Limits { isolation: Isolation::Restricted, ..Limits::default() }] {
        let is_limited = limits.isolation == Isolation::Restricted;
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
    let place = Place::new(Isolation::AsYou, |_| {}).await;
    let agent = place.machine.agent().await;
    let held = Port::hold();
    let port = held.address.port();
    let text = format!("setsid {} & sleep 0.2; exit", server(port));
    place.terminal(agent, Limits::as_you(), &text).await;
    place.until(agent, |found| found.iter().any(|one| serves(one, port) && one.terminal.is_none())).await;
    let shown = place.until_serving(agent, port).await;
    place.stop(shown.workspace, &shown).await.unwrap();
    assert_eq!(place.all().await, []);
}

#[tokio::test]
async fn agents_with_limits_have_the_same_port_and_can_not_name_another() {
    let place = Place::new(Isolation::Restricted, |_| {}).await;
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
    let place = Place::new(Isolation::AsYou, |_| {}).await;
    let (agent, other) = (place.machine.agent().await, place.machine.agent().await);
    let held = [Port::hold(), Port::hold()];
    let ports = held.each_ref().map(|held| held.address.port());
    for (agent, port) in [agent, other].into_iter().zip(ports) {
        said(&place.machine, agent, &in_background(&format!("setsid {}", server(port)))).await;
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
