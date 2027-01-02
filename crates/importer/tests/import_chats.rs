//! Chats that the user had with a harness on a machine, without this hub.

use std::time::Duration;

use crate::support::{Earlier, World};
use huxflux_agents::{agent, delete_agent};
use huxflux_importer::{
    ChatState, ChatsService, ImportedChat, NewChats, PickedChat, SavedChats, WhichChats, WhichImported,
    chat_imports, import_chats, imported_chats, saved_chats,
};
use huxflux_kernel::{Account, AgentId, ImportId, MachineId, Result, Supervisor};
use huxflux_policy::{Caller, Subject};
use huxflux_protocol::{
    ChatEntry, ChatList, ChatOnMachine, ChatPart, ChatRepository, LIST_CHATS, ListChats, READ_CHAT, ReadChat,
};
use huxflux_testkit::Runner;
use huxflux_workspaces::{add_repository, repositories, workspace};
use rusqlite::Connection;
use serde_json::{Value, json};
use tokio::{task::JoinHandle, time::timeout};
use tokio_util::sync::CancellationToken;

const AT: i64 = 1_700_000_000_000;

pub(crate) fn picked(session: &str) -> PickedChat {
    PickedChat {
        session: session.into(),
        folder: "/home/me/app".into(),
        title: Some(format!("Chat {session}")),
        changed_at_ms: Some(AT),
        stay: false,
    }
}

pub(crate) fn from(machine: MachineId, chats: Vec<PickedChat>) -> NewChats {
    NewChats { machine, harness: "claude".into(), account: Account::First, import: None, chats }
}

fn app() -> ChatRepository {
    ChatRepository {
        folder: "/home/me/app".into(),
        url: Some("git@example.com:me/app.git".into()),
        line: Some("fix".into()),
        is_main_line: false,
        is_top: true,
    }
}

pub(crate) fn all(connection: &Connection) -> Result<Vec<ImportedChat>> {
    imported_chats(connection, &WhichImported::default())
}

pub(crate) fn user(text: &str) -> ChatEntry {
    ChatEntry::User { text: text.into() }
}

fn says(text: &str) -> ChatEntry {
    ChatEntry::Agent { kind: "text".into(), content: json!({ "text": text }) }
}

pub(crate) fn whole(said: Vec<ChatEntry>) -> ChatPart {
    ChatPart { said, has_folder: true, repository: Some(app()), more: false }
}

pub(crate) fn serve(world: &World) -> (CancellationToken, JoinHandle<()>) {
    let service = ChatsService { store: world.hub.store.clone(), live: world.hub.live.clone() };
    let stop = CancellationToken::new();
    let stopped = stop.clone().cancelled_owned();
    let running = Supervisor::new(Duration::from_secs(5)).with(service).run(stopped);
    (stop, tokio::spawn(async { running.await.unwrap() }))
}

pub(crate) async fn pick(world: &World, chats: Vec<PickedChat>) -> ImportId {
    let new = from(world.machine, chats);
    world.hub.write(move |tx| import_chats(tx, Caller::User, new)).await.unwrap()
}

/// Once none of them waits any more, the newest first.
pub(crate) async fn finished(world: &World) -> Vec<ImportedChat> {
    let mut events = world.hub.store.subscribe();
    let waiting = async {
        loop {
            let chats = world.hub.read(all).await;
            if chats.iter().all(|chat| chat.state != ChatState::Waiting) {
                return chats;
            }
            _ = events.recv().await;
        }
    };
    timeout(Duration::from_secs(10), waiting).await.unwrap()
}

pub(crate) async fn read_by(runner: &mut Runner, part: &ChatPart) -> ReadChat {
    let question = runner.answer(part).await;
    assert_eq!(question.kind, READ_CHAT);
    serde_json::from_value(question.data).unwrap()
}

#[tokio::test]
async fn only_the_user_picks_and_only_real_ones() {
    let world = World::new().await;
    let agent = Caller::Agent(Subject { agent: AgentId::generate(), project: None });
    let cases = [
        (agent, from(world.machine, vec![picked("a")]), "user_only"),
        (Caller::User, from(MachineId::generate(), vec![picked("a")]), "machine_not_found"),
        (Caller::User, from(world.machine, vec![]), "invalid_chats"),
    ];
    for (caller, new, code) in cases {
        let refused = world.hub.write(move |tx| import_chats(tx, caller, new)).await;
        assert_eq!(refused.unwrap_err().code(), code);
    }
    assert_eq!(world.hub.read(all).await, []);
}

#[tokio::test]
async fn a_chat_becomes_an_agent_with_everything_that_was_said() {
    let world = World::new().await;
    let mut runner = world.hub.connect(world.machine).await;
    let (stop, ended) = serve(&world);
    pick(&world, vec![picked("a")]).await;

    let call = json!({ "toolCallId": "1", "title": "Run tests", "status": "completed", "rawOutput": "ok" });
    let first = ChatPart { more: true, ..whole(vec![user("Fix it"), says("I will")]) };
    let asked = read_by(&mut runner, &first).await;
    assert_eq!((asked.session.as_str(), asked.folder.as_str(), asked.after), ("a", "/home/me/app", 0));
    let rest = vec![ChatEntry::Agent { kind: "tool_call".into(), content: call.clone() }, user("Thanks")];
    assert_eq!(read_by(&mut runner, &whole(rest)).await.after, 2);

    let chats = finished(&world).await;
    let id = chats[0].agent.unwrap();
    let made = world.hub.read(move |connection| agent(connection, id)).await;
    assert_eq!((made.name.as_str(), made.harness.as_str()), ("Chat a", "claude"));
    let said = world.said(id).await;
    let kinds: Vec<_> = said.iter().map(|(kind, _)| kind.as_str()).collect();
    assert_eq!(kinds, ["message", "text", "tool_call", "message", "copied"]);
    assert_eq!((&said[0].1["text"], &said[1].1["text"]), (&json!("Fix it"), &json!("I will")));
    assert_eq!(said[2].1, call, "as the harness reported it");
    let added = world.hub.read(repositories).await.remove(0);
    assert_eq!((added.name.as_str(), added.url.as_deref()), ("app", Some("git@example.com:me/app.git")));
    assert_eq!(added.folders[0].folder, "/home/me/app");
    assert!(runner.pending().await.is_empty(), "nothing happens to its files before the next message");
    assert_eq!(world.hub.events_about("import").await, ["import.chat_changed"; 2]);
    stop.cancel();
    ended.await.unwrap();
}

#[tokio::test]
async fn one_that_stays_goes_on_in_its_folder() {
    let world = World::new().await;
    let mut runner = world.hub.connect(world.machine).await;
    let (_stop, _ended) = serve(&world);
    pick(&world, ["a", "b"].map(|one| PickedChat { stay: true, ..picked(one) }).into()).await;
    for _ in 0..2 {
        read_by(&mut runner, &whole(vec![user("Hi")])).await;
    }
    let chats = finished(&world).await;
    let used = async |chat: &ImportedChat| {
        let id = chat.agent.unwrap();
        let place = world.hub.read(move |connection| agent(connection, id)).await.workspace;
        world.hub.read(move |connection| workspace(connection, place)).await.unwrap().used_folder
    };
    assert_eq!(used(&chats[1]).await.as_deref(), Some("/home/me/app"));
    assert_eq!(used(&chats[0]).await, None, "the first one is there already");
}

#[tokio::test]
async fn nothing_is_made_twice_until_the_user_deletes_it() {
    let world = World::new().await;
    let mut runner = world.hub.connect(world.machine).await;
    let (_stop, _ended) = serve(&world);
    pick(&world, vec![picked("a"), picked("a")]).await;
    read_by(&mut runner, &whole(vec![user("Hi")])).await;
    let id = finished(&world).await[0].agent.unwrap();
    pick(&world, vec![picked("a")]).await;
    assert_eq!(finished(&world).await.len(), 1);
    assert_eq!(world.agents().await.len(), 1);

    world.hub.write(move |tx| delete_agent(tx, Caller::User, id, true)).await.unwrap();
    pick(&world, vec![picked("a")]).await;
    read_by(&mut runner, &whole(vec![user("Hi")])).await;
    let chats = finished(&world).await;
    assert_ne!((chats.len(), chats[0].agent), (1, Some(id)));
    assert_eq!(world.agents().await.len(), 1);
}

#[tokio::test]
async fn one_that_fails_says_why_and_does_not_stop_the_others() {
    let world = World::new().await;
    let mut runner = world.hub.connect(world.machine).await;
    let (_stop, _ended) = serve(&world);
    pick(&world, vec![picked("gone"), picked("empty"), picked("good")]).await;
    runner.refuse("session_lost").await;
    read_by(&mut runner, &whole(vec![])).await;
    read_by(&mut runner, &whole(vec![user("Hi")])).await;
    let chats = finished(&world).await;
    let shown: Vec<_> = chats.iter().map(|chat| (chat.state, chat.problem.as_deref())).collect();
    let expected = [
        (ChatState::Done, None),
        (ChatState::Failed, Some("Nothing was said in this chat.")),
        (ChatState::Failed, Some("It didn't work.")),
    ];
    assert_eq!(shown, expected);

    pick(&world, vec![picked("gone")]).await;
    read_by(&mut runner, &whole(vec![user("Hi")])).await;
    assert!(finished(&world).await.iter().any(|chat| chat.session == "gone" && chat.agent.is_some()));
}

#[tokio::test]
async fn it_waits_for_the_machine_and_goes_on_after_a_restart() {
    let world = World::new().await;
    let (stop, ended) = serve(&world);
    pick(&world, vec![picked("a")]).await;
    stop.cancel();
    ended.await.unwrap();
    assert_eq!(world.hub.read(all).await[0].state, ChatState::Waiting);

    let mut runner = world.hub.connect(world.machine).await;
    let (_stop, _ended) = serve(&world);
    read_by(&mut runner, &whole(vec![user("Hi")])).await;
    assert_eq!(finished(&world).await[0].state, ChatState::Done);
}

#[tokio::test]
async fn those_picked_together_are_counted_and_listed_in_pages() {
    let world = World::new().await;
    let first = pick(&world, vec![picked("a"), picked("b"), picked("c")]).await;
    let second = pick(&world, vec![picked("d")]).await;
    assert_ne!(first, second);
    let more = NewChats { import: Some(first), ..from(world.machine, vec![picked("e")]) };
    let same = world.hub.write(move |tx| import_chats(tx, Caller::User, more)).await.unwrap();
    assert_eq!(same, first);

    let imports = world.hub.read(chat_imports).await;
    let mut counts: Vec<_> = imports.iter().map(|one| (one.id, one.waiting, one.done, one.failed)).collect();
    counts.sort_by_key(|one| one.1);
    assert_eq!(counts, [(second, 1, 0, 0), (first, 4, 0, 0)]);

    let page = async |before| {
        let which = WhichImported { import: Some(first), before, limit: Some(2), ..WhichImported::default() };
        world.hub.read(move |connection| imported_chats(connection, &which)).await
    };
    let newest = page(None).await;
    let older = page(newest.last().map(|chat| chat.position)).await;
    let sessions =
        |chats: &[ImportedChat]| -> Vec<_> { chats.iter().map(|one| one.session.clone()).collect() };
    assert_eq!(
        (sessions(&newest), sessions(&older)),
        (vec!["e".into(), "c".into()], vec!["b".into(), "a".into()])
    );
}

#[tokio::test]
async fn one_that_failed_can_be_tried_again_from_what_is_known() {
    let world = World::new().await;
    let mut runner = world.hub.connect(world.machine).await;
    let (_stop, _ended) = serve(&world);
    pick(&world, vec![PickedChat { stay: true, ..picked("a") }]).await;
    read_by(&mut runner, &whole(vec![])).await;
    let failed = finished(&world).await.remove(0);
    assert_eq!((failed.state, failed.changed_at_ms, failed.stay), (ChatState::Failed, Some(AT), true));
    assert_eq!((failed.code.as_deref(), failed.can_try_again), (Some("empty_chat"), false));

    let ImportedChat { session, folder, title, changed_at_ms, stay, .. } = failed;
    pick(&world, vec![PickedChat { session, folder, title, changed_at_ms, stay }]).await;
    read_by(&mut runner, &whole(vec![user("Hi")])).await;
    assert_eq!(finished(&world).await[0].state, ChatState::Done);
}

async fn list(
    world: &World,
    runner: &mut Runner,
    text: Option<&str>,
    chats: Vec<ChatOnMachine>,
) -> Result<SavedChats> {
    let text = text.map(Into::into);
    let which =
        WhichChats { harness: "claude".into(), account: Account::First, after: Some("x".into()), text };
    let answer = ChatList { chats, next: Some("y".into()) };
    let asking = saved_chats(&world.hub.store, &world.hub.live, world.machine, which);
    let (found, question) = tokio::join!(asking, runner.answer(&answer));
    assert_eq!(question.kind, LIST_CHATS);
    assert_eq!(serde_json::from_value::<ListChats>(question.data).unwrap().after.as_deref(), Some("x"));
    found
}

#[tokio::test]
async fn the_list_tells_what_is_here_already() {
    let world = World::new().await;
    let mut runner = world.hub.connect(world.machine).await;
    let url = "https://example.com/me/app";
    let id = world.hub.write(|tx| add_repository(tx, Caller::User, "App", Some(url))).await.unwrap();
    let one = |session: &str, repository| ChatOnMachine {
        session: session.into(),
        folder: "/home/me/app".into(),
        title: None,
        changed_at_ms: Some(AT),
        has_folder: true,
        repository,
    };
    let chats = || {
        let inside = ChatRepository { is_top: false, ..app() };
        vec![one("a", Some(app())), one("b", Some(inside)), one("c", None)]
    };
    let found = list(&world, &mut runner, None, chats()).await.unwrap();
    assert_eq!(found.next.as_deref(), Some("y"));
    let shown = |found: &SavedChats| -> Vec<_> {
        found.chats.iter().map(|one| (one.repository_id, one.can_stay, one.agent)).collect()
    };
    assert_eq!(shown(&found), [(Some(id), true, None), (Some(id), false, None), (None, false, None)]);

    let (_stop, _ended) = serve(&world);
    pick(&world, vec![PickedChat { stay: true, ..picked("a") }]).await;
    read_by(&mut runner, &whole(vec![user("Hi")])).await;
    let agent = finished(&world).await[0].agent;
    let found = list(&world, &mut runner, None, chats()).await.unwrap();
    assert_eq!(shown(&found)[0], (Some(id), false, agent), "its folder is in use now");
    assert_eq!(world.hub.read(repositories).await.len(), 1);
}

#[tokio::test]
async fn one_from_the_earlier_version_is_known_too() {
    let (world, earlier) = (World::new().await, Earlier::new());
    earlier.repository("app", json!({}));
    earlier.agent("one", "app", json!({ "session_id": "a" }));
    earlier.message("one", "user", "Hello", 1, Value::Null);
    world.import(&earlier).await;
    pick(&world, vec![picked("a")]).await;
    let chats = world.hub.read(all).await;
    assert_eq!((chats.len(), chats[0].agent), (1, Some(world.agent("one").await.id)));
}

#[tokio::test]
async fn a_machine_that_cannot_search_sends_all_and_the_hub_picks() {
    let world = World::new().await;
    let mut runner = world.hub.connect(world.machine).await;
    let one = |title: &str, folder: &str| ChatOnMachine {
        session: title.into(),
        folder: folder.into(),
        title: Some(title.into()),
        changed_at_ms: None,
        has_folder: true,
        repository: None,
    };
    let chats = vec![one("Fix the login", "/home/me/app"), one("Login", "/home/me/web"), one("Plan", "/tmp")];
    let found = list(&world, &mut runner, Some("LOGIN app"), chats).await.unwrap();
    let titles: Vec<_> = found.chats.iter().map(|one| one.title.as_deref()).collect();
    assert_eq!((titles, found.next.as_deref()), (vec![Some("Fix the login")], Some("y")));
}
