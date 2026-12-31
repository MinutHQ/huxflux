use crate::support::{as_agent, hub, load, next_start, said, say, talk};
use huxflux_agents::{
    Activity, EarlierAgent, EarlierMessage, EarlierSession, EarlierTurn, Happened, NameSource, import_agent,
    last_turns, transcript, turn_result, user_message,
};
use huxflux_kernel::{AgentId, MachineId, RepositoryId, Result};
use huxflux_policy::Caller;
use huxflux_protocol::{PREPARE_WORKSPACE, PrepareWorkspace, SESSION_LOST, WorkspacePrepared};
use huxflux_testkit::Hub;
use huxflux_workspaces::{WorkspaceState, add_repository, set_repository_folder, workspace};
use serde_json::json;

fn message(text: &str, sender: Option<&str>) -> EarlierMessage {
    EarlierMessage { text: text.into(), sender: sender.map(Into::into), sent_at_ms: 1_000 }
}

fn earlier(machine: MachineId, repository: RepositoryId) -> EarlierAgent {
    let call = Happened::ToolCall {
        title: "Bash: ls".into(),
        input: json!({ "command": "ls" }),
        output: Some("a.txt".into()),
        failed: false,
    };
    EarlierAgent {
        name: "Fix login".into(),
        harness: "claude".into(),
        machine,
        repository: Some(repository),
        folder: Some("/trees/fix".into()),
        can_use_folder: true,
        base: Some("main".into()),
        line: Some("me/fix".into()),
        started_by: None,
        session: Some(EarlierSession { session: "s-1".into(), tokens: Some(1200), size: Some(200_000) }),
        turns: vec![
            EarlierTurn {
                message: message("Look around", None),
                happened: vec![
                    Happened::Thinking("Hm".into()),
                    call,
                    Happened::Message(message("Hurry", None)),
                    Happened::Text("One file".into()),
                ],
            },
            EarlierTurn { message: message("From a friend", Some("Backend")), happened: vec![] },
        ],
    }
}

async fn world() -> (Hub, EarlierAgent) {
    let hub = hub();
    let machine = hub.pair().await;
    let repository = hub.write(|tx| add_repository(tx, Caller::User, "app", None)).await.unwrap();
    hub.write(move |tx| set_repository_folder(tx, Caller::User, repository, machine, "/app")).await.unwrap();
    (hub, earlier(machine, repository))
}

async fn import(hub: &Hub, caller: Caller, earlier: EarlierAgent) -> Result<AgentId, &'static str> {
    hub.write(move |tx| import_agent(tx, caller, earlier)).await.map_err(|error| error.code())
}

#[tokio::test]
async fn in_the_same_folder_the_harness_goes_on_with_its_own_session() {
    let (hub, earlier) = world().await;
    let machine = earlier.machine;
    let agent = import(&hub, Caller::User, earlier).await.unwrap();
    let known = load(&hub, agent).await;
    assert_eq!((known.name.as_str(), known.name_source), ("Fix login", NameSource::User));
    assert_eq!(said(&hub, agent).await, ["Look around", "Hm", "Hurry", "One file", "From a friend"]);
    let newest = hub.read(move |connection| transcript(connection, agent, None, 1)).await.remove(0);
    assert!(!known.reading.unread && known.reading.read_to >= newest.seq && newest.seq > 0);

    let mut runner = hub.connect(machine).await;
    let (command, prepare) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    assert!(prepare.direct);
    runner.done(command, &WorkspacePrepared { folder: "/trees/fix".into() }).await;
    assert_eq!(load(&hub, agent).await.activity, Activity::Idle);
    let (_, start) = talk(&hub, &mut runner, agent, "Go on").await;
    assert_eq!((start.session.as_deref(), start.handover), (Some("s-1"), false));
}

#[tokio::test]
async fn a_session_that_is_gone_is_replaced_by_everything_that_was_said() {
    let (hub, earlier) = world().await;
    let machine = earlier.machine;
    let agent = import(&hub, Caller::User, earlier).await.unwrap();
    let mut runner = hub.connect(machine).await;
    let (command, _) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    runner.done(command, &WorkspacePrepared { folder: "/trees/fix".into() }).await;
    say(&hub, agent, "Go on").await;
    let (command, _) = next_start(&mut runner).await;
    runner.fail(command, SESSION_LOST).await;
    let (_, start) = next_start(&mut runner).await;
    assert_eq!((start.session, start.handover), (None, true));
}

#[tokio::test]
async fn without_its_folder_it_gets_a_new_one_with_the_first_message() {
    let (hub, mut earlier) = world().await;
    earlier.can_use_folder = false;
    let machine = earlier.machine;
    let agent = import(&hub, Caller::User, earlier).await.unwrap();
    let place = load(&hub, agent).await.workspace;
    let state = async || hub.read(move |connection| workspace(connection, place)).await.unwrap().state;
    assert_eq!(state().await, WorkspaceState::Planned);
    say(&hub, agent, "Go on").await;
    let mut runner = hub.connect(machine).await;
    let (command, prepare) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    assert_eq!((prepare.from.as_deref(), prepare.base.as_deref()), (Some("me/fix"), Some("main")));
    assert!(!prepare.direct && prepare.line.unwrap().contains("fix-login"));
    runner.done(command, &WorkspacePrepared { folder: "/w/1".into() }).await;
    let (_, start) = next_start(&mut runner).await;
    assert_eq!((start.message.text.as_str(), start.folder.as_str()), ("Go on", "/w/1"));
    assert_eq!((start.session, start.handover), (None, true), "the session belongs to the other folder");
    let entries = hub.read(move |connection| transcript(connection, agent, None, 100)).await;
    let moved = entries.iter().find(|entry| entry.kind == "copied").unwrap();
    assert_eq!(moved.content["folder"], "/trees/fix");
}

#[tokio::test]
async fn a_repository_without_a_place_fails_the_message_and_not_the_agent() {
    let (hub, earlier) = world().await;
    let repository = hub.write(|tx| add_repository(tx, Caller::User, "lost", None)).await.unwrap();
    let machine = earlier.machine;
    let earlier = EarlierAgent { repository: Some(repository), can_use_folder: false, ..earlier };
    let agent = import(&hub, Caller::User, earlier).await.unwrap();
    say(&hub, agent, "Go on").await;
    let result = hub.read(move |connection| turn_result(connection, agent)).await.unwrap();
    assert_eq!(result.failure.unwrap().code, "repository_not_on_machine");
    hub.write(move |tx| set_repository_folder(tx, Caller::User, repository, machine, "/lost")).await.unwrap();
    say(&hub, agent, "Again").await;
    hub.connect(machine).await.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
}

#[tokio::test]
async fn what_happened_elsewhere_gives_no_permission_and_is_no_news() {
    let (hub, earlier) = world().await;
    let agent = import(&hub, Caller::User, earlier).await.unwrap();
    let asked = hub.read(move |connection| user_message(connection, agent, "Look around")).await;
    assert_eq!(asked, None);
    assert_eq!(hub.read(last_turns).await, []);
    assert_eq!(hub.events_about(&format!("agent:{agent}")).await, ["agent.created"]);
}

#[tokio::test]
async fn only_the_user_can_import() {
    let (hub, earlier) = world().await;
    let agent = import(&hub, Caller::User, earlier.clone()).await.unwrap();
    assert_eq!(import(&hub, as_agent(agent), earlier.clone()).await, Err("user_only"));
    let nameless = EarlierAgent { name: " ".into(), can_use_folder: false, ..earlier };
    assert_eq!(import(&hub, Caller::User, nameless).await, Err("invalid_name"));
}
