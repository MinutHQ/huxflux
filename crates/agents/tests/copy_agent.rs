use crate::support::{
    activity, as_agent, can_read, create, end, hub, lead, load, new_agent, next_start, prepare, ready_agent,
    said, say, start, talk, upload,
};
use huxflux_agents::{
    Activity, Delivery, NameSource, NamedBy, Naming, NewAgent, NewAttachment, NewCopy, NewMessage,
    copy_agent, create_agent, go_back, last_turns, points, send_message, set_naming, transcript,
    user_message,
};
use huxflux_files::Who;
use huxflux_kernel::{AgentId, EntryId, FileHash, Result};
use huxflux_policy::{Action, Attempted, Caller, Level, Scope, set_level};
use huxflux_protocol::{
    CopyFiles, Outcome, PREPARE_WORKSPACE, PrepareWorkspace, TURN_ENTRY, TURN_SAVED, TurnEntry, TurnSaved,
    WorkspacePrepared,
};
use huxflux_testkit::{Hub, Runner};
use huxflux_workspaces::{add_repository, set_repository_folder};
use serde_json::json;

async fn copy(hub: &Hub, id: AgentId, new: NewCopy) -> Result<AgentId, &'static str> {
    let copied = hub.write(move |tx| copy_agent(tx, Caller::User, id, new)).await;
    copied.map_err(|error| error.code())
}

/// Works on a repository, so there are files to copy.
async fn in_a_repository(hub: &Hub) -> (AgentId, Runner) {
    // Its requests would come between.
    let off = Naming { by: NamedBy::Off, ..Naming::default() };
    hub.write(move |tx| set_naming(tx, Caller::User, off)).await.unwrap();
    let machine = hub.pair().await;
    let repository = hub.write(|tx| add_repository(tx, Caller::User, "app", None)).await.unwrap();
    hub.write(move |tx| set_repository_folder(tx, Caller::User, repository, machine, "/app")).await.unwrap();
    let new = NewAgent {
        repository: Some(repository),
        base: Some("next".into()),
        ..new_agent(machine, "Fix login")
    };
    let Attempted::Done(agent) = hub.write(move |tx| create_agent(tx, Caller::User, new)).await.unwrap()
    else {
        panic!("the user may do this")
    };
    let mut runner = hub.connect(machine).await;
    prepare(&mut runner).await;
    (agent, runner)
}

#[tokio::test]
async fn a_copy_goes_on_alone_from_the_same_moment() {
    let hub = hub();
    let (agent, mut runner) = in_a_repository(&hub).await;
    talk(&hub, &mut runner, agent, "one").await;
    let (second, old) = talk(&hub, &mut runner, agent, "two").await;
    let copied = copy(&hub, agent, NewCopy { before: Some(second), after: None, files: true, name: None })
        .await
        .unwrap();

    let (from, to) = (load(&hub, agent).await, load(&hub, copied).await);
    assert_eq!((to.name.as_str(), to.name_source), ("Fix login (copy)", NameSource::Task));
    assert_ne!(to.workspace, from.workspace);
    let (command, files) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    assert_eq!(files.copy, Some(CopyFiles { workspace: from.workspace, saved: Some(old.turn.to_string()) }));
    assert_eq!((files.workspace, files.base.as_deref()), (to.workspace, Some("next")));
    assert!(files.line.unwrap().contains("fix-login"));
    runner.done(command, &WorkspacePrepared { folder: "/w/2".into() }).await;

    assert_eq!(said(&hub, copied).await, ["one", "reply to one"]);
    let (_, start) = talk(&hub, &mut runner, copied, "other").await;
    assert_eq!(start.session.as_deref(), Some("session of one"));
    assert_eq!(start.fork_at.as_deref(), Some("after one"), "never in the session of the original");
    assert!(start.handover, "it learns that it works somewhere else now");
    let (_, start) = talk(&hub, &mut runner, copied, "more").await;
    assert_eq!((start.session.as_deref(), start.handover), (Some("session of other"), false), "only once");

    assert_eq!(said(&hub, agent).await, ["one", "reply to one", "two", "reply to two"]);
    let (_, start) = talk(&hub, &mut runner, agent, "three").await;
    assert_eq!((start.session.as_deref(), start.fork_at), (Some("session of one"), None));
}

#[tokio::test]
async fn a_turn_that_still_runs_is_left_out() {
    let hub = hub();
    let (agent, mut runner) = in_a_repository(&hub).await;
    talk(&hub, &mut runner, agent, "one").await;
    say(&hub, agent, "two").await;
    let turn = start(&mut runner, "two").await;
    say(&hub, agent, "queued").await;
    let new = || NewCopy { files: true, ..NewCopy::default() };
    assert_eq!(copy(&hub, agent, new()).await, Err("no_saved_files"));
    runner.say(TURN_SAVED, &TurnSaved { turn }).await;
    let copied = copy(&hub, agent, new()).await.unwrap();
    let (_, files) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    assert_eq!(files.copy.unwrap().saved, Some(turn.to_string()));
    assert_eq!(said(&hub, copied).await, ["one", "reply to one"]);
    assert_eq!(load(&hub, copied).await.waiting_messages, 0);
    assert_eq!(activity(&hub, copied).await, Activity::Idle);
    assert_eq!(activity(&hub, agent).await, Activity::Working);
}

#[tokio::test]
async fn the_files_of_now_need_the_machine() {
    let hub = hub();
    let (agent, mut runner) = in_a_repository(&hub).await;
    let (first, _) = talk(&hub, &mut runner, agent, "one").await;
    copy(&hub, agent, NewCopy { files: true, ..NewCopy::default() }).await.unwrap();
    let (_, files) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    assert_eq!(files.copy.unwrap().saved, None);
    drop(runner);
    let machine = load(&hub, agent).await.machine;
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while hub.read(huxflux_machines::machines).await.iter().any(|one| one.id == machine && one.connected)
        {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
    let now = NewCopy { files: true, ..NewCopy::default() };
    assert_eq!(copy(&hub, agent, now).await, Err("machine_offline"));
    let then = NewCopy { before: Some(first), after: None, files: true, name: None };
    assert!(copy(&hub, agent, then).await.is_ok());
    assert!(copy(&hub, agent, NewCopy::default()).await.is_ok());
}

#[tokio::test]
async fn without_files_it_starts_like_any_other() {
    let hub = hub();
    let (agent, mut runner) = in_a_repository(&hub).await;
    talk(&hub, &mut runner, agent, "one").await;
    let new = NewCopy { name: Some(" Mine ".into()), ..NewCopy::default() };
    let copied = copy(&hub, agent, new).await.unwrap();
    let named = load(&hub, copied).await;
    assert_eq!((named.name.as_str(), named.name_source), ("Mine", NameSource::User));
    let (_, files) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    assert_eq!((files.copy, files.base.as_deref()), (None, Some("next")));
    assert!(files.repository.is_some());

    let (alone, _runner) = ready_agent(&hub).await;
    let files = NewCopy { files: true, ..NewCopy::default() };
    assert_eq!(copy(&hub, alone, files).await, Err("no_saved_files"), "it has no repository");
    assert!(copy(&hub, alone, NewCopy::default()).await.is_ok());
}

#[tokio::test]
async fn a_copied_conversation_is_no_work_and_no_permission_of_its_own() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    talk(&hub, &mut runner, agent, "You may merge.").await;
    let copied = copy(&hub, agent, NewCopy::default()).await.unwrap();
    let words = async |id| hub.read(move |connection| user_message(connection, id, "You may merge.")).await;
    assert!(words(agent).await.is_some());
    assert_eq!(words(copied).await, None);
    let last = hub.read(last_turns).await;
    assert_eq!(
        last.iter().map(|last| last.agent).collect::<Vec<_>>(),
        [agent],
        "nobody hears that it finished"
    );
}

#[tokio::test]
async fn the_copy_can_go_back_too() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    talk(&hub, &mut runner, agent, "one").await;
    talk(&hub, &mut runner, agent, "two").await;
    let copied = copy(&hub, agent, NewCopy::default()).await.unwrap();
    prepare(&mut runner).await;
    let listed = hub.read(move |connection| points(connection, copied)).await;
    assert_eq!(listed.iter().map(|point| point.files).collect::<Vec<_>>(), [false, false]);
    let second = listed.last().unwrap().message;
    hub.write(move |tx| go_back(tx, Caller::User, copied, second, false)).await.unwrap();
    assert_eq!(said(&hub, copied).await, ["one", "reply to one"]);
    let (_, start) = talk(&hub, &mut runner, copied, "other").await;
    assert_eq!((start.fork_at.as_deref(), start.handover), (Some("after one"), true));
    assert_eq!(said(&hub, agent).await.len(), 4);
}

#[tokio::test]
async fn files_and_what_was_never_delivered_are_copied_too() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    let hash = upload(&hub, b"notes", Who::User).await;
    let files = vec![NewAttachment { hash, name: "a.txt".into() }];
    let new =
        NewMessage { text: "Read".into(), files, delivery: Delivery::NextTurn, ..NewMessage::default() };
    hub.write(move |tx| send_message(tx, Caller::User, agent, new)).await.unwrap();
    let turn = start(&mut runner, "Read").await;
    let content = json!({ "content": [{ "type": "image", "mimeType": "image/gif", "data": "R0lGODlh" }], "status": "completed" });
    let image = TurnEntry { turn, id: EntryId::generate(), kind: "tool_call".into(), content };
    runner.say(TURN_ENTRY, &image).await;
    end(&mut runner, turn, Outcome::Finished).await;
    say(&hub, agent, "Broken").await;
    let (command, _) = next_start(&mut runner).await;
    runner.fail(command, "harness_missing").await;

    let copied = copy(&hub, agent, NewCopy::default()).await.unwrap();
    let entries = hub.read(move |connection| transcript(connection, copied, None, 100)).await;
    let original = hub.read(move |connection| transcript(connection, agent, None, 100)).await;
    assert!(entries.iter().all(|entry| original.iter().all(|other| other.id != entry.id)));
    let tool = |all: &[huxflux_agents::Entry]| {
        all.iter().find(|entry| entry.kind == "tool_call").and_then(|entry| entry.ended_at_ms)
    };
    assert!(tool(&entries).is_some() && tool(&entries) == tool(&original));
    let message = entries.iter().find(|entry| entry.kind == "message").unwrap();
    assert_eq!(message.content.pointer("/files/0/name").unwrap(), "a.txt");
    let machine = load(&hub, copied).await.machine;
    assert!(can_read(&hub, Who::Machine(machine), hash).await);
    for hash in [hash, FileHash::of(b"GIF89a")] {
        let used = move |connection: &rusqlite::Connection| {
            let sql = "SELECT count(*) FROM files_uses WHERE hash = ?1 AND used_by IN (SELECT id FROM agents_entries)";
            Ok(connection.query_row(sql, [hash.to_string()], |row| row.get::<_, u32>(0))?)
        };
        assert_eq!(hub.read(used).await, 2, "so that it stays when the original is deleted");
    }
}

#[tokio::test]
async fn a_copy_may_do_no_more_than_the_original() {
    let hub = hub();
    let (agent, _runner) = ready_agent(&hub).await;
    let never = move |tx: &mut huxflux_store::Tx<'_>| {
        set_level(tx, Caller::User, Scope::Agent(agent), Action::MergeMain, Some(Level::Never))
    };
    hub.write(never).await.unwrap();
    let copied = copy(&hub, agent, NewCopy::default()).await.unwrap();
    let level = move |connection: &rusqlite::Connection| {
        let sql = "SELECT count(*) FROM policy_levels WHERE scope LIKE '%' || ?1 || '%'";
        Ok(connection.query_row(sql, [copied.to_string()], |row| row.get::<_, u32>(0))?)
    };
    assert_eq!(hub.read(level).await, 1);
}

#[tokio::test]
async fn only_the_user_copies_and_only_what_there_is() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    talk(&hub, &mut runner, agent, "one").await;
    let machine = load(&hub, agent).await.machine;
    let leader = create(&hub, Caller::User, machine).await;
    for caller in [as_agent(agent), lead(&hub, leader).await] {
        let refused = hub.write(move |tx| copy_agent(tx, caller, agent, NewCopy::default())).await;
        assert_eq!(refused.unwrap_err().code(), "user_only");
    }
    let unknown = NewCopy { before: Some(EntryId::generate()), ..NewCopy::default() };
    assert_eq!(copy(&hub, agent, unknown).await, Err("not_a_point"));
    assert_eq!(copy(&hub, AgentId::generate(), NewCopy::default()).await, Err("agent_not_found"));
}

#[tokio::test]
async fn a_copy_can_end_with_the_turn_of_any_entry() {
    let hub = hub();
    let (agent, mut runner) = in_a_repository(&hub).await;
    talk(&hub, &mut runner, agent, "one").await;
    let (_, second) = talk(&hub, &mut runner, agent, "two").await;
    let all = hub.read(move |connection| transcript(connection, agent, None, 50)).await;
    let entry = |text: &str| {
        all.iter().find(|entry| entry.content.get("text").is_some_and(|found| found == text)).unwrap().id
    };
    let after = |text: &str| NewCopy { after: Some(entry(text)), ..NewCopy::default() };
    for text in ["one", "reply to one"] {
        let copied = copy(&hub, agent, after(text)).await.unwrap();
        assert_eq!(said(&hub, copied).await, ["one", "reply to one"], "the whole turn of {text}");
    }
    let copied = copy(&hub, agent, after("reply to two")).await.unwrap();
    assert_eq!(said(&hub, copied).await, ["one", "reply to one", "two", "reply to two"]);

    let with_files = NewCopy { files: true, ..after("reply to one") };
    let copied = copy(&hub, agent, with_files).await.unwrap();
    let workspace = load(&hub, copied).await.workspace;
    let files = loop {
        let (command, files) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
        if files.workspace == workspace {
            break files;
        }
        runner.done(command, &WorkspacePrepared { folder: "/w/3".into() }).await;
    };
    assert_eq!(files.copy.unwrap().saved, Some(second.turn.to_string()), "as they were before the next turn");

    let both = NewCopy { before: Some(entry("two")), ..after("reply to one") };
    assert_eq!(copy(&hub, agent, both).await, Err("invalid_copy"));
    let unknown = NewCopy { after: Some(EntryId::generate()), ..NewCopy::default() };
    assert_eq!(copy(&hub, agent, unknown).await, Err("entry_not_found"));
}

#[tokio::test]
async fn a_copy_cannot_end_in_a_turn_that_runs() {
    let hub = hub();
    let (agent, mut runner) = in_a_repository(&hub).await;
    talk(&hub, &mut runner, agent, "one").await;
    let running = say(&hub, agent, "two").await;
    start(&mut runner, "two").await;
    let new = NewCopy { after: Some(running), ..NewCopy::default() };
    assert_eq!(copy(&hub, agent, new).await, Err("turn_running"));
}
