//! What still runs on a machine, as the hub asks before it stops one.
#![cfg(target_os = "linux")]

use std::time::Duration;

use huxflux_kernel::{TerminalId, WorkspaceId};
use huxflux_protocol::{
    LOOK_FOR_PROCESSES, Limits, OPEN_TERMINAL, OpenTerminal, RunsIn, StillRunning, Terminal, TerminalPlace,
    TerminalSize, WRITE_TERMINAL, WriteTerminal,
};
use huxflux_workspaces::WorkspaceState;
use tokio::{
    process::Command,
    time::{sleep, timeout},
};

use crate::support::{Machine, SOON, wait_while};

async fn until(machine: &Machine, any: bool) {
    let waiting = async {
        loop {
            let content = serde_json::json!({});
            let asked = machine.hub.live.ask::<StillRunning>(machine.id, LOOK_FOR_PROCESSES, &content, SOON);
            if asked.await.unwrap().any == any {
                return;
            }
            sleep(Duration::from_millis(10)).await;
        }
    };
    timeout(SOON, waiting).await.unwrap_or_else(|_| panic!("never {any}"));
}

async fn end(command: &str) {
    let ended = Command::new("pkill").args(["--full", "--exact", command]).status().await.unwrap();
    assert!(ended.success(), "{command} doesn't run");
}

#[tokio::test]
async fn what_an_agent_left_in_the_background_still_runs_after_its_program() {
    let machine = Machine::start("", |setup| setup.idle = Duration::ZERO).await;
    // Neither tells by its parent whose it is, and each lacks something else.
    for (number, start) in [(1, "cd / && /bin/sleep"), (2, "/usr/bin/env -i /bin/sleep")] {
        let agent = machine.agent().await;
        wait_while(&machine, agent, WorkspaceState::Preparing).await;
        until(&machine, false).await;
        let seconds = 100_000 + std::process::id() * 10 + number;
        machine.say(agent, &format!("shell ({start} {seconds} >/dev/null 2>&1 &)")).await;
        assert_eq!(machine.outcome(agent).await.0, "finished");
        // By then, the agent's own program is gone.
        sleep(Duration::from_millis(500)).await;
        until(&machine, true).await;
        end(&format!("/bin/sleep {seconds}")).await;
        until(&machine, false).await;
    }
}

#[tokio::test]
async fn a_shell_that_waits_does_not_count_but_what_it_runs_does() {
    let machine = Machine::start("", |_| {}).await;
    let agent = machine.agent().await;
    let workspace = wait_while(&machine, agent, WorkspaceState::Preparing).await.id;
    let first = open(&machine, workspace).await;
    until(&machine, false).await;
    write(&machine, first, "/bin/sleep 300\r").await;
    until(&machine, true).await;
    write(&machine, first, "\u{3}").await;
    until(&machine, false).await;
    write(&machine, first, "exec /bin/sleep 300\r").await;
    until(&machine, true).await;
}

async fn open(machine: &Machine, workspace: WorkspaceId) -> TerminalPlace {
    let (id, size) = (TerminalId::generate(), TerminalSize { columns: 80, rows: 24 });
    let new = OpenTerminal { id, workspace, script: None, limits: Limits::full(RunsIn::Machine), size };
    let opened: Terminal = machine.hub.live.ask(machine.id, OPEN_TERMINAL, &new, SOON).await.unwrap();
    TerminalPlace { workspace: Some(workspace), terminal: opened.id }
}

async fn write(machine: &Machine, place: TerminalPlace, text: &str) {
    let content = WriteTerminal { place, text: text.into() };
    machine.hub.live.ask::<()>(machine.id, WRITE_TERMINAL, &content, SOON).await.unwrap();
}
