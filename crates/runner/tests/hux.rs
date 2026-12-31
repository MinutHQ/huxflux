//! Tools as commands. Here the test runs `hux` itself. In `cli`, a real agent runs the real program.
#![cfg(unix)]

use std::{
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use crate::{support::Machine, tools::with_tools};
use huxflux_agents::{AsCommand, NewMessage, send_message};
use huxflux_harness::ToolsAs;
use huxflux_hux::{DONE, FAILED, Terminal, WAITING, WRONG_USE, run};
use huxflux_kernel::AgentId;
use huxflux_policy::Caller;
use huxflux_runner::{Hux, Setup};
use serde_json::Value;
use tokio::{
    fs,
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
    task::spawn_blocking,
};

const NOTE: &str = "Tools of Huxflux are available in your shell. Run `hux` to see them.)";

pub(crate) fn hux(setup: &mut Setup) {
    setup.hux = Some(Hux { program: "/bin/true".into(), http: reqwest::Client::new() });
}

pub(crate) async fn sockets(machine: &Machine) -> Vec<PathBuf> {
    let mut entries = fs::read_dir(machine.setup.home.join("sockets")).await.unwrap();
    let mut found = Vec::new();
    while let Some(entry) = entries.next_entry().await.unwrap() {
        found.push(entry.path());
    }
    found
}

async fn finished(machine: &Machine, agent: AgentId, message: &str) -> String {
    machine.say(agent, message).await;
    assert_eq!(machine.outcome(agent).await.0, "finished");
    machine.texts(agent).await.pop().unwrap()
}

/// The exit code and what was printed.
pub(crate) async fn command(socket: &Path, arguments: &[&str]) -> (u8, String) {
    let arguments: Vec<_> = arguments.iter().map(ToString::to_string).collect();
    let socket = socket.to_owned();
    let work = spawn_blocking(move || {
        let (mut output, mut problems) = (Vec::new(), Vec::new());
        let mut terminal =
            Terminal { input: &mut "the gate".as_bytes(), output: &mut output, problems: &mut problems };
        let code = run(arguments, Some(&socket), &mut terminal).unwrap();
        (code, String::from_utf8([output, problems].concat()).unwrap())
    });
    work.await.unwrap()
}

#[tokio::test]
async fn an_agent_that_cannot_use_mcp_gets_commands() {
    let machine = with_tools("no-mcp", hux).await;
    let agent = machine.agent().await;
    assert_eq!(finished(&machine, agent, "say x").await, "x");
    assert_eq!(finished(&machine, agent, "note").await, "", "it was told once");
    let sockets = sockets(&machine).await;
    let [socket] = sockets.as_slice() else { panic!("{sockets:?}") };
    let folder = fs::metadata(socket.parent().unwrap()).await.unwrap();
    assert_eq!(folder.permissions().mode() & 0o777, 0o700);

    let (code, list) = command(socket, &[]).await;
    assert!(code == DONE && list.contains("\n  knock  Knocks at a door.\n"), "{list}");
    assert!(!list.contains("ring"), "a tool for leaders only: {list}");
    let (code, help) = command(socket, &["knock", "--help"]).await;
    assert_eq!((code, help.as_str()), (DONE, "Knocks at a door.\n\n  --at <string>\n"));
    let (code, waiting) = command(socket, &["knock", "--at", "-", "--json"]).await;
    let waiting: Value = serde_json::from_str(&waiting).unwrap();
    assert!(code == WAITING && waiting["done"] == false && waiting["waiting_for"].is_string(), "{waiting}");
    let (code, unknown) = command(socket, &["ring"]).await;
    assert!(code == WRONG_USE && unknown.starts_with("There is no tool called ring."), "{unknown}");
}

#[tokio::test]
async fn a_program_is_told_about_its_commands_in_its_first_message() {
    let machine = with_tools("no-mcp,commands", hux).await;
    let agent = machine.agent().await;
    let command =
        NewMessage { text: "/review\nnote".into(), command: AsCommand::Always, ..NewMessage::default() };
    machine.hub.write(move |tx| send_message(tx, Caller::User, agent, command)).await.unwrap();
    assert_eq!(machine.outcome(agent).await.0, "finished");
    assert_eq!(machine.texts(agent).await[1], "ran /review", "it would be the command's argument");
    assert_eq!(finished(&machine, agent, "note").await, NOTE);
    assert_eq!(machine.texts(agent).await[2], "note", "the user sees only their own words");
}

#[tokio::test]
async fn an_agent_with_mcp_gets_no_commands_unless_the_user_wants_them() {
    let machine = with_tools("", hux).await;
    let agent = machine.agent().await;
    assert_eq!(finished(&machine, agent, "tools\nnote").await, "knock");
    assert_eq!(sockets(&machine).await, [] as [PathBuf; 0]);

    let machine = with_tools("", |setup| {
        hux(setup);
        let fake = setup.harnesses.named("fake").unwrap().clone();
        let fake = serde_json::to_string(&[huxflux_harness::Harness { tools: ToolsAs::Commands, ..fake }]);
        setup.harnesses.add(&fake.unwrap()).unwrap();
    })
    .await;
    let agent = machine.agent().await;
    assert_eq!(finished(&machine, agent, "tools\nnote").await, format!("none{NOTE}"));
}

#[tokio::test]
async fn a_socket_ends_with_its_program() {
    let mut machine = with_tools("no-mcp", hux).await;
    let agent = machine.agent().await;
    finished(&machine, agent, "say x").await;
    let first = sockets(&machine).await;
    machine.restart().await;
    finished(&machine, agent, "say x").await;
    let second = sockets(&machine).await;
    assert_eq!((first.len(), second.len()), (1, 1));
    assert_ne!(first, second);
    let (code, text) = command(&first[0], &["knock"]).await;
    assert!(code == FAILED && text.starts_with("Huxflux can't be reached"), "{text}");
}

#[tokio::test]
async fn an_agent_hears_that_the_hub_is_away_or_no_longer_knows_it() {
    let machine = with_tools("no-mcp", |setup| {
        hux(setup);
        // Nothing listens there, but the runner still has its connection.
        setup.tools_url = Some("http://127.0.0.1:9/v1/mcp".into());
    })
    .await;
    let agent = machine.agent().await;
    finished(&machine, agent, "say x").await;
    let (code, text) = command(&sockets(&machine).await[0], &["knock"]).await;
    assert!(code == FAILED && text.contains("Nothing was done."), "{text}");

    let machine = with_tools("no-mcp", hux).await;
    let agent = machine.agent().await;
    finished(&machine, agent, "say x").await;
    let sql = "UPDATE tools_agents SET token_hash = NULL";
    let forget = move |tx: &mut huxflux_store::Tx<'_>| Ok(tx.connection().execute(sql, [])?);
    machine.hub.write(forget).await.unwrap();
    let (code, text) = command(&sockets(&machine).await[0], &["knock"]).await;
    assert!(code == FAILED && !text.contains("can't be reached"), "{text}");
}

#[tokio::test]
async fn a_request_that_is_too_large_is_refused() {
    let machine = with_tools("no-mcp", hux).await;
    let agent = machine.agent().await;
    finished(&machine, agent, "say x").await;
    let mut stream = UnixStream::connect(&sockets(&machine).await[0]).await.unwrap();
    stream.write_all(&vec![b'x'; 2 * 1024 * 1024]).await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    assert!(answer.contains("too much for one call"), "{answer}");
}
