//! Chats that the user had with a harness in a terminal.

use std::time::Duration;

use huxflux_kernel::{Account, Result};
use huxflux_protocol::{
    ChatEntry, ChatList, ChatPart, ChatRepository, LIST_CHATS, ListChats, READ_CHAT, ReadChat,
};
use huxflux_testkit::fake_saved::{SAVED, saved, words};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use tokio::{
    fs,
    time::{sleep, timeout},
};

use crate::support::{Machine, SOON, fake, git, with_repository};

/// Adds a harness that has these chats.
async fn with_chats(machine: &mut Machine, quirks: &str, chats: &[Value]) {
    let file = machine.files.path().join("saved.json");
    fs::write(&file, serde_json::to_vec(chats).unwrap()).await.unwrap();
    let mut harness = fake("talker", quirks);
    harness.environment.insert(SAVED.into(), file.to_str().unwrap().into());
    machine.shut_down().await;
    machine.setup.harnesses.add(&serde_json::to_string(&[harness]).unwrap()).unwrap();
    machine.start_again();
}

/// Waits for the connection, because nothing here tells when it is ready.
async fn ask<T: DeserializeOwned>(
    machine: &Machine,
    kind: &'static str,
    content: &(impl Serialize + Sync),
) -> Result<T> {
    let asking = async {
        loop {
            match machine.hub.live.ask(machine.id, kind, content, SOON).await {
                Err(error) if error.code() == "machine_not_connected" => {
                    sleep(Duration::from_millis(5)).await;
                }
                answer => return answer,
            }
        }
    };
    timeout(SOON, asking).await.unwrap()
}

async fn list(machine: &Machine, harness: &str, after: Option<String>) -> Result<ChatList> {
    let content = ListChats { harness: harness.into(), account: Account::First, after, text: None };
    ask(machine, LIST_CHATS, &content).await
}

async fn read(machine: &Machine, session: &str, folder: &str, after: usize) -> Result<ChatPart> {
    let (session, folder) = (session.into(), folder.into());
    let content = ReadChat { harness: "talker".into(), account: Account::First, session, folder, after };
    ask(machine, READ_CHAT, &content).await
}

#[tokio::test]
async fn they_are_listed_with_their_repository_and_without_those_of_the_hub() {
    let (mut machine, folder, _) = with_repository().await;
    git(&folder, &["checkout", "--quiet", "-b", "fix"]).await;
    fs::create_dir(folder.join("deep")).await.unwrap();
    let (top, deep) = (folder.to_str().unwrap(), folder.join("deep"));
    let own = machine.setup.home.join("workspaces/1");
    let own = own.to_str().unwrap();
    let plain = machine.files.path().to_str().unwrap().to_owned();
    let chats = [
        saved("o1", own, "Ours", &[]),
        saved("o2", own, "Ours", &[]),
        saved("a", top, "Fix it", &[]),
        saved("b", deep.to_str().unwrap(), "Deep", &[]),
        saved("c", &plain, "Plain", &[]),
        saved("d", "/gone", "Gone", &[]),
    ];
    with_chats(&mut machine, "", &chats).await;

    let first = list(&machine, "talker", None).await.unwrap();
    let known = |is_top| ChatRepository {
        folder: top.into(),
        url: None,
        line: Some("fix".into()),
        is_main_line: true,
        is_top,
    };
    let shown = |list: &ChatList| -> Vec<_> {
        list.chats.iter().map(|one| (one.session.clone(), one.has_folder, one.repository.clone())).collect()
    };
    let expected = [("a".to_owned(), true, Some(known(true))), ("b".to_owned(), true, Some(known(false)))];
    assert_eq!(shown(&first), expected, "a page with only the hub's own is skipped");
    assert_eq!(first.chats[0].title.as_deref(), Some("Fix it"));
    let last = list(&machine, "talker", first.next).await.unwrap();
    assert_eq!(shown(&last), [("c".to_owned(), true, None), ("d".to_owned(), false, None)]);
    assert_eq!(last.next, None);
}

#[tokio::test]
async fn one_is_read_in_parts() {
    let mut machine = Machine::start("", |_| {}).await;
    let much = "x".repeat(3 * 1024 * 1024);
    let call = json!({ "sessionUpdate": "tool_call", "toolCallId": "1", "status": "completed" });
    let updates = [words("user", "1", "Hi"), words("agent", "2", &much), call, words("agent", "3", &much)];
    with_chats(&mut machine, "", &[saved("a", "/gone", "", &updates)]).await;

    let first = read(&machine, "a", "/gone", 0).await.unwrap();
    assert!(first.more);
    assert_eq!((first.said.len(), first.has_folder), (3, false));
    assert_eq!(first.said[0], ChatEntry::User { text: "Hi".into() });
    let last = ChatEntry::Agent { kind: "text".into(), content: json!({ "text": much }) };
    for _ in 0..2 {
        let rest = read(&machine, "a", "/gone", 3).await.unwrap();
        assert_eq!(
            (&rest.said[..], rest.more),
            (std::slice::from_ref(&last), false),
            "also without the first"
        );
    }
    assert_eq!(read(&machine, "b", "/gone", 0).await.unwrap_err().code(), "session_lost");
}

#[tokio::test]
async fn a_client_learns_why_there_are_none() {
    let mut machine = Machine::start("", |_| {}).await;
    assert_eq!(list(&machine, "fake", None).await.unwrap_err().code(), "not_supported");
    assert_eq!(list(&machine, "missing", None).await.unwrap_err().code(), "harness_missing");
    assert_eq!(list(&machine, "odd", None).await.unwrap_err().code(), "unknown_harness");
    with_chats(&mut machine, "signed-out", &[]).await;
    assert_eq!(list(&machine, "talker", None).await.unwrap_err().code(), "sign_in_required");
}

#[tokio::test]
async fn a_search_goes_through_all_pages_at_once() {
    let mut machine = Machine::start("", |_| {}).await;
    let chats: Vec<_> = (0..9)
        .map(|number| {
            let title = if number % 4 == 0 { "Fix the Login" } else { "Plan" };
            saved(&number.to_string(), "/gone/shop", title, &[])
        })
        .collect();
    with_chats(&mut machine, "", &chats).await;
    let search = async |text: &str| {
        let (harness, text) = ("talker".into(), Some(text.into()));
        let content = ListChats { harness, account: Account::First, after: None, text };
        let found: ChatList = ask(&machine, LIST_CHATS, &content).await.unwrap();
        assert_eq!(found.next, None);
        found.chats.into_iter().map(|one| one.session).collect::<Vec<_>>()
    };
    assert_eq!(search("login SHOP").await, ["0", "4", "8"]);
    assert_eq!(search("nothing").await, [""; 0]);
}
