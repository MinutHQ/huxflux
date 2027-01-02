use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use axum::{
    Extension,
    body::{Body, Bytes, to_bytes},
    extract::Request,
    http::{
        Method, StatusCode,
        header::{CONTENT_RANGE, RANGE},
    },
    middleware::{Next, from_fn},
    response::{IntoResponse, Response},
};
use futures_util::stream;
use huxflux_agents::{
    AgentFile, AsCommand, Delivery, NewAttachment, NewMessage, fetch_file, files, machine_routes,
    send_message,
};
use huxflux_files::{Who, routes, save_file, use_file};
use huxflux_kernel::{AgentId, FileHash};
use huxflux_policy::Caller;
use huxflux_runner::Setup;
use huxflux_web::Web;
use huxflux_workspaces::WorkspaceState;
use tokio::{fs, net::TcpListener, sync::watch, time::timeout};

use crate::support::{Machine, SOON, remove, wait_while, workspace_of};

/// What the machine asked for, and how many answers get lost on their way.
#[derive(Clone, Default)]
pub(crate) struct Wire(Arc<Mutex<(Vec<String>, usize)>>);

impl Wire {
    fn log(&self) -> Vec<String> {
        self.0.lock().unwrap().0.clone()
    }

    async fn pass(self, request: Request, next: Next) -> Response {
        let header = if request.method() == Method::GET { RANGE } else { CONTENT_RANGE };
        let range = request.headers().get(header).map(|range| range.to_str().unwrap().to_owned());
        let method = request.method().clone();
        let response = next.run(request).await;
        let is_lost = {
            let mut state = self.0.lock().unwrap();
            if let Some(range) = range {
                state.0.push(range);
            }
            let is_lost = state.1 > 0 && method != Method::POST;
            state.1 -= usize::from(is_lost);
            is_lost
        };
        match (is_lost, method) {
            (true, Method::GET) => {
                let (parts, body) = response.into_parts();
                let body = to_bytes(body, usize::MAX).await.unwrap();
                let half = Ok::<Bytes, std::io::Error>(body.slice(..body.len() / 2));
                let cut = stream::iter([half, Err(std::io::Error::other("cut"))]);
                Response::from_parts(parts, Body::from_stream(cut))
            }
            (true, _) => StatusCode::BAD_GATEWAY.into_response(),
            (false, _) => response,
        }
    }
}

/// A machine that can reach the hub's files. The first `lost` answers with content break off.
pub(crate) async fn with_files(quirks: &str, lost: usize) -> (Machine, Wire) {
    with_files_and(quirks, lost, |_| {}).await
}

pub(crate) async fn with_files_and(
    quirks: &str,
    lost: usize,
    change: impl FnOnce(&mut Setup),
) -> (Machine, Wire) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let hub = format!("http://{}", listener.local_addr().unwrap());
    let machine = Machine::start(quirks, |setup| {
        setup.files.as_mut().unwrap().hub = hub;
        change(setup);
    })
    .await;
    let wire = Wire(Arc::new(Mutex::new((Vec::new(), lost))));
    let on_the_way = wire.clone();
    let (app, _) = routes().split_for_parts();
    let app = app
        .merge(machine_routes())
        .layer(from_fn(move |request, next| on_the_way.clone().pass(request, next)))
        .layer(Extension(machine.hub.files.clone()))
        .with_state(Web::new(machine.hub.store.clone()));
    tokio::spawn(async move { axum::serve(listener, app).await });
    (machine, wire)
}

pub(crate) async fn upload(machine: &Machine, content: &[u8]) -> FileHash {
    let (files, content) = (machine.hub.files.clone(), content.to_vec());
    let save = move |tx: &mut huxflux_store::Tx<'_>| save_file(tx, &files, &content, Who::User, "test");
    machine.hub.write(save).await.unwrap().hash
}

pub(crate) async fn send(
    machine: &Machine,
    to: AgentId,
    text: &str,
    files: &[(FileHash, &str)],
    delivery: Delivery,
) {
    let files = files.iter().map(|(hash, name)| NewAttachment { hash: *hash, name: (*name).into() });
    let new = NewMessage {
        text: text.into(),
        tags: Vec::new(),
        reply_to: None,
        files: files.collect(),
        delivery,
        key: None,
        is_answer: false,
        command: AsCommand::Never,
    };
    machine.hub.write(move |tx| send_message(tx, Caller::User, to, new)).await.unwrap();
}

/// The newest file that the user asked for, once there is an answer.
async fn fetch(machine: &Machine, agent: AgentId, path: &str) -> AgentFile {
    let path = path.to_owned();
    machine.hub.write(move |tx| fetch_file(tx, Caller::User, agent, &path)).await.unwrap();
    let answered = async {
        loop {
            let file = machine.hub.read(move |connection| files(connection, agent)).await.remove(0);
            if file.file.is_some() || file.failure.is_some() {
                return file;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, answered).await.unwrap()
}

pub(crate) async fn folder(machine: &Machine, agent: AgentId) -> PathBuf {
    wait_while(machine, agent, WorkspaceState::Preparing).await;
    machine.setup.home.join("workspaces").join(workspace_of(machine, agent).await.id.to_string())
}

fn large() -> Vec<u8> {
    (0..2_500_000_u32).map(|number| (number % 251) as u8).collect()
}

#[tokio::test]
async fn an_agent_sees_images_and_can_open_other_files() {
    let (machine, _) = with_files("", 0).await;
    let agent = machine.agent().await;
    let (image, note) = (upload(&machine, b"GIF89a").await, upload(&machine, b"one").await);
    let files = [(image, "a.gif"), (note, "my note.txt")];
    let seen = "image/gif R0lGODlh,my note.txt=one";
    send(&machine, agent, "files\nwait", &files, Delivery::NextTurn).await;
    machine.until_texts(agent, &["files\nwait", seen]).await;
    send(&machine, agent, "more", &files, Delivery::ThisTurn).await;
    assert_eq!(machine.outcome(agent).await, ("finished".into(), None));
    assert_eq!(machine.texts(agent).await.last().unwrap(), &format!("heard more {seen}"));

    send(&machine, agent, "", &files, Delivery::NextTurn).await;
    machine.outcome(agent).await;
    assert_eq!(machine.texts(agent).await.last().unwrap(), seen, "without any text");
}

#[tokio::test]
async fn large_files_continue_after_a_lost_connection() {
    let (machine, wire) = with_files("", 2).await;
    let agent = machine.agent().await;
    let content = large();
    let hash = upload(&machine, &content).await;
    send(&machine, agent, "folders", &[(hash, "a.bin")], Delivery::NextTurn).await;
    assert_eq!(machine.outcome(agent).await, ("finished".into(), None));
    let log = wire.log();
    assert_eq!((log.len(), log[0].as_str()), (3, "bytes=0-2499999"));
    assert!(log[1..].iter().all(|range| !range.starts_with("bytes=0-")), "{log:?}");
    let folders: Vec<PathBuf> = serde_json::from_str(machine.texts(agent).await.last().unwrap()).unwrap();
    let mut found = fs::read_dir(&folders[0]).await.unwrap();
    let file = found.next_entry().await.unwrap().unwrap();
    assert!(found.next_entry().await.unwrap().is_none(), "nothing unfinished is left");
    assert!(fs::read(file.path()).await.unwrap() == content);
}

#[tokio::test]
async fn an_upload_continues_after_a_lost_answer() {
    let (machine, wire) = with_files("", 1).await;
    let agent = machine.agent().await;
    let content = large();
    fs::write(folder(&machine, agent).await.join("out.bin"), &content).await.unwrap();
    let file = fetch(&machine, agent, "out.bin").await.file.unwrap();
    assert_eq!((file.hash, file.name.as_str(), file.size), (FileHash::of(&content), "out.bin", 2_500_000));
    let parts = ["bytes 0-1048575/2500000", "bytes 1048576-2097151/2500000", "bytes 2097152-2499999/2500000"];
    assert_eq!(wire.log(), parts, "nothing was sent twice");
    let read = move |tx: &mut huxflux_store::Tx<'_>| use_file(tx, Who::User, file.hash, &[], "test");
    machine.hub.write(read).await.unwrap();
}

#[tokio::test]
async fn only_files_of_the_workspace_can_be_fetched() {
    let (machine, _) = with_files("", 0).await;
    let agent = machine.agent().await;
    let (folder, secret) = (folder(&machine, agent).await, machine.files.path().join("secret"));
    fs::write(&secret, "secret").await.unwrap();
    fs::create_dir(folder.join("sub")).await.unwrap();
    fs::write(folder.join("sub/empty"), "").await.unwrap();
    #[cfg(unix)]
    fs::symlink(&secret, folder.join("link")).await.unwrap();
    let absolute = folder.join("sub/empty");
    for (path, expected) in [
        ("sub/empty", None),
        (absolute.to_str().unwrap(), None),
        ("sub/../../../../secret", Some("outside_workspace")),
        (secret.to_str().unwrap(), Some("outside_workspace")),
        #[cfg(unix)]
        ("link", Some("outside_workspace")),
        ("sub", Some("file_missing")),
        ("nothing", Some("file_missing")),
    ] {
        let file = fetch(&machine, agent, path).await;
        assert_eq!(file.failure.map(|failure| failure.code), expected.map(Into::into), "{path}");
    }
}

#[tokio::test]
async fn a_turn_whose_files_cannot_come_fails_and_says_why() {
    let (mut machine, _) = with_files("", 0).await;
    let agent = machine.agent().await;
    let hash = upload(&machine, b"one").await;
    folder(&machine, agent).await;
    machine.shut_down().await;
    machine.setup.files.as_mut().unwrap().token = watch::Sender::new("wrong".to_owned().into()).subscribe();
    machine.start_again();
    send(&machine, agent, "say never", &[(hash, "a.txt")], Delivery::NextTurn).await;
    assert_eq!(machine.outcome(agent).await, ("failed".into(), Some("file_refused".into())));
    machine.say(agent, "say next").await;
    machine.outcome(agent).await;
    assert_eq!(machine.texts(agent).await.last().unwrap(), "next");
}

#[tokio::test]
async fn received_files_are_restored_and_go_with_the_workspace() {
    let (machine, wire) = with_files("", 0).await;
    let agent = machine.agent().await;
    let hash = upload(&machine, b"one").await;
    for changed in [false, true, false] {
        send(&machine, agent, "files", &[(hash, "a.txt")], Delivery::NextTurn).await;
        machine.outcome(agent).await;
        assert_eq!(machine.texts(agent).await.last().unwrap(), "a.txt=one");
        let received =
            machine.setup.home.join("files").join(workspace_of(&machine, agent).await.id.to_string());
        let file = fs::read_dir(&received).await.unwrap().next_entry().await.unwrap().unwrap().path();
        if changed {
            assert_eq!(wire.log().len(), 1, "it was still here");
            fs::write(file, "two").await.unwrap();
        }
    }
    assert_eq!(wire.log().len(), 2, "the agent had changed its copy");
    remove(&machine, agent, false).await;
    let mut left = fs::read_dir(machine.setup.home.join("files")).await.unwrap();
    assert!(left.next_entry().await.unwrap().is_none());
}
