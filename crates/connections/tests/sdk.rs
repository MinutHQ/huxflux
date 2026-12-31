//! The official clients against a hub, with a machine that this test plays. First run `npm ci` in `examples`.

use std::{collections::BTreeSet, path::Path, process::Stdio};

use crate::support::{World, form};
use huxflux_access::Rights;
use huxflux_protocol::{
    ANSWER, GiveAnswer, Outcome, PREPARE_WORKSPACE, PrepareWorkspace, RunnerCommand, START_TURN, STOP_TURN,
    StartTurn, StopTurn, TurnStarted, WorkspacePrepared,
};
use serde::de::DeserializeOwned;
use tokio::{net::TcpListener, process::Command};

fn read<T: DeserializeOwned>(command: RunnerCommand) -> T {
    serde_json::from_value(command.data).unwrap()
}

/// Does everything at once, except work that should wait or ask.
async fn play(mut world: World) {
    loop {
        let command = world.runner.next().await;
        let id = command.id;
        match command.kind.as_str() {
            PREPARE_WORKSPACE => {
                read::<PrepareWorkspace>(command);
                world.runner.done(id, &WorkspacePrepared { folder: "/w".into() }).await;
            }
            START_TURN => {
                let start: StartTurn = read(command);
                world.runner.done(id, &TurnStarted { session: Some("one".into()) }).await;
                let text = start.message.text;
                match text.lines().last().unwrap() {
                    "wait" => {}
                    "ask" => drop(world.asks(start.turn, form("Which one?")).await),
                    text => world.finish(start.turn, &format!("Done: {text}")).await,
                }
            }
            ANSWER => {
                let given: GiveAnswer = read(command);
                assert_eq!(given.answer["content"]["name"], "blue");
                world.finish(given.turn, "Done: ask").await;
            }
            STOP_TURN => {
                let stop: StopTurn = read(command);
                world.runner.done(id, &()).await;
                world.end(stop.turn, Outcome::Stopped).await;
            }
            other => panic!("{other}"),
        }
    }
}

async fn run(program: &str) {
    let world = World::new().await;
    let port = TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap().port();
    let callback = format!("http://127.0.0.1:{port}/told");
    let callbacks = BTreeSet::from([callback.parse().unwrap()]);
    let usual = crate::support::rights(world.machine);
    world.allow(Rights { workers: 10, tokens: 1_000_000, callbacks, ..usual }).await;
    world.follow_along();
    let (url, key) = (world.address().await, world.key.clone());
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples");
    let mut node = Command::new("node");
    node.arg(program).current_dir(folder).env("HUXFLUX_URL", url).env("HUXFLUX_KEY", key);
    node.env("HUXFLUX_CALLBACK", callback);
    let node = node.env("NO_PROXY", "127.0.0.1").stdin(Stdio::null()).kill_on_drop(true).output();
    let output = tokio::select! {
        output = node => output.unwrap(),
        () = play(world) => panic!("the machine stopped"),
    };
    let said = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{said}\n{}", String::from_utf8_lossy(&output.stderr));
}

#[tokio::test]
#[ignore = "needs the clients from npm"]
async fn the_official_clients_of_mcp_work() {
    run("mcp.check.ts").await;
}

#[tokio::test]
#[ignore = "needs the clients from npm"]
async fn the_example_for_mcp_works() {
    run("mcp.ts").await;
}

#[tokio::test]
#[ignore = "needs the clients from npm"]
async fn the_official_client_of_a2a_works() {
    run("a2a.check.ts").await;
}

#[tokio::test]
#[ignore = "needs the clients from npm"]
async fn the_example_for_a2a_works() {
    run("a2a.ts").await;
}
