use crate::support::{User, World, connect, rights, tool, work};
use huxflux_agents::{NewMessage, send_message};
use huxflux_artifacts::{
    Copied, NewComment, NewVersion, ReceivedFile, comment_artifact, keep_copy, manifest, publish_artifact,
};
use huxflux_commonartifacts::{By, Rights};
use huxflux_connections::{Kind, NewRequest};
use huxflux_files::{Who, save_file};
use huxflux_kernel::{AgentId, ArtifactId, PullId};
use huxflux_policy::{Caller, Subject};
use huxflux_pulls::{Check, CheckState, Details, Merge, Mergeable, PullState, Summary};
use huxflux_store::{NewEvent, Replay, Tx};
use rusqlite::params;
use serde_json::{Value, json};

const URL: &str = "https://code.example.com/a/b/pull/7";

/// What the outside agent has heard, apart from how its requests stand.
async fn heard(world: &World) -> Vec<(String, Value)> {
    world.catch_up().await;
    let Replay::Events(events) = world.hub.store.events_after(0, 10_000).await.unwrap() else { panic!() };
    let topic = format!("connection:{}", world.me);
    let about_others = ["message.", "pull_request.", "artifact."];
    let is_it = |kind: &str| about_others.iter().any(|start| kind.starts_with(start));
    let events = events.into_iter().filter(|event| event.topic == topic && is_it(&event.kind));
    events.map(|event| (event.kind, event.data)).collect()
}

async fn kinds(world: &World) -> Vec<String> {
    heard(world).await.into_iter().map(|(kind, _)| kind).collect()
}

fn details(state: PullState, commit: &str, checks: &[CheckState]) -> Details {
    let summary = Summary {
        number: 7,
        url: URL.into(),
        title: "Secret plan".into(),
        state,
        author: "someone".into(),
        from: None,
        line: "work".into(),
        commit: commit.into(),
        base: "main".into(),
        created_at_ms: 0,
        updated_at_ms: 0,
        closed_at_ms: None,
    };
    let check = |state: &CheckState| Check {
        name: "test".into(),
        commit: commit.into(),
        state: *state,
        url: None,
        note: None,
    };
    let merge = Merge { mergeable: Mergeable::Unknown, reasons: vec![], note: None, is_queued: false };
    let checks = checks.iter().map(check).collect();
    Details { summary, merge, checks, reviews: vec![], threads: vec![], comments: vec![] }
}

fn say(tx: &mut Tx<'_>, pull: PullId, kind: &'static str, data: Value) -> huxflux_kernel::Result<()> {
    tx.publish(NewEvent { topic: format!("pull:{pull}"), kind, actor: None, data })
}

/// As the hub saves it once the code host has answered.
async fn found(world: &World, pull: PullId, agent: AgentId, now: Details) {
    let save = move |tx: &mut Tx<'_>| {
        let sql = "INSERT INTO pulls (id, host, repository, number, summary, details)
                   VALUES (?1, 'code.example.com', 'a/b', 7, ?2, ?3)
                   ON CONFLICT (id) DO UPDATE SET summary = excluded.summary, details = excluded.details";
        let (summary, details) = (serde_json::to_string(&now.summary)?, serde_json::to_string(&now)?);
        tx.connection().execute(sql, params![pull.to_string(), summary, details])?;
        let link =
            "INSERT OR IGNORE INTO pulls_links (pull, agent, state, since_ms) VALUES (?1, ?2, 'found', 0)";
        if tx.connection().execute(link, [pull.to_string(), agent.to_string()])? == 1 {
            say(tx, pull, "pull.linked", json!({ "agent": agent }))?;
        }
        say(tx, pull, "pull.changed", json!({}))
    };
    world.run(save).await.unwrap();
}

#[tokio::test]
async fn each_change_of_a_pull_request_is_told_once_also_after_the_end() {
    let mut world = World::new().await;
    world.catch_up().await;
    let (id, turn) = world.working("Go").await;
    let agent = world.load(id).await.request.agent;
    world.end(turn, huxflux_protocol::Outcome::Finished).await;
    world.catch_up().await;
    let pull = PullId::generate();
    let (failed, passed, pending) = (CheckState::Failed, CheckState::Passed, CheckState::Pending);
    let steps: [(PullState, &str, &[CheckState], &[&str]); 11] = [
        (PullState::Draft, "1", &[], &["pull_request.opened"]),
        (PullState::Open, "1", &[pending, passed], &[]),
        (PullState::Open, "1", &[pending, failed], &["pull_request.checks_failed"]),
        (PullState::Open, "1", &[pending, pending], &[]),
        (PullState::Open, "1", &[passed, failed], &[]),
        (PullState::Open, "1", &[passed, CheckState::Skipped], &["pull_request.checks_passed"]),
        (PullState::Open, "2", &[passed, CheckState::Cancelled], &[]),
        (PullState::Open, "2", &[passed], &["pull_request.checks_passed"]),
        (PullState::Closed, "2", &[failed], &["pull_request.closed"]),
        (PullState::Open, "2", &[], &[]),
        (PullState::Merged, "3", &[passed], &["pull_request.merged"]),
    ];
    let mut expected = Vec::new();
    for (state, commit, checks, news) in steps {
        found(&world, pull, agent, details(state, commit, checks)).await;
        expected.extend_from_slice(news);
        assert_eq!(kinds(&world).await, expected, "{state:?} {commit} {checks:?}");
    }
    for (kind, data) in heard(&world).await {
        assert_eq!(data, json!({ "request": id, "url": URL }), "{kind}");
    }
}

#[tokio::test]
async fn nobody_hears_of_the_pull_requests_of_others() {
    let mut world = World::new().await;
    world.catch_up().await;
    let (id, _) = world.working("Go").await;
    let agent = world.load(id).await.request.agent;
    let mine = std::mem::replace(&mut world.me, connect(&world.hub, rights(world.machine)).await.0);
    let pull = PullId::generate();
    found(&world, pull, agent, details(PullState::Merged, "1", &[])).await;
    found(&world, pull, AgentId::generate(), details(PullState::Merged, "2", &[])).await;
    assert_eq!(kinds(&world).await, [""; 0]);
    world.me = mine;
    assert_eq!(kinds(&world).await, ["pull_request.opened", "pull_request.merged"]);
    world.take_back().await;
    found(&world, pull, agent, details(PullState::Open, "3", &[CheckState::Failed])).await;
    assert_eq!(kinds(&world).await.len(), 2, "nothing more without a key");
}

async fn publish(world: &World, agent: AgentId, artifact: Option<ArtifactId>) -> ArtifactId {
    let base = artifact.map(|_| 1);
    let words = format!("# Done {base:?}");
    let (from, store) = (Who::Machine(world.machine), world.hub.files.clone());
    let caller = Caller::Agent(Subject { agent, project: None });
    let publish = move |tx: &mut Tx<'_>| {
        let hash = save_file(tx, &store, words.as_bytes(), from, "upload")?.hash;
        let files = vec![ReceivedFile { path: "notes.md".into(), hash }];
        let (title, text) = (Some("Secret plan".into()), Some("What was done".into()));
        publish_artifact(
            tx,
            caller,
            &NewVersion { artifact, base, title, text, files, ..NewVersion::default() },
        )
    };
    world.run(publish).await.unwrap().id
}

#[tokio::test]
async fn versions_and_comments_of_artifacts_are_told_without_their_words() {
    let mut world = World::new().await;
    world.catch_up().await;
    let (id, turn) = world.working("Go").await;
    let agent = world.load(id).await.request.agent;
    let artifact = publish(&world, agent, None).await;
    world.finish(turn, "Done").await;
    world.catch_up().await;
    publish(&world, agent, Some(artifact)).await;
    let new = NewComment { version: 2, place: None, text: "Secret words".into() };
    let comment = world.run(move |tx| comment_artifact(tx, User, artifact, new)).await.unwrap();
    let made = |version: u32| {
        ("artifact.published".into(), json!({ "request": id, "artifact": artifact, "version": version }))
    };
    let heard = heard(&world).await;
    assert_eq!(heard.first(), Some(&made(1)));
    assert_eq!(
        heard[2..],
        [
            made(2),
            ("artifact.commented".into(), json!({ "request": id, "artifact": artifact, "comment": comment })),
        ]
    );
    world.me = connect(&world.hub, rights(world.machine)).await.0;
    assert_eq!(kinds(&world).await, [""; 0]);
}

#[tokio::test]
async fn a_version_from_another_home_is_not_told() {
    let mut world = World::new().await;
    world.catch_up().await;
    let (id, _) = world.working("Go").await;
    let artifact = publish(&world, world.load(id).await.request.agent, None).await;
    let store = world.hub.files.clone();
    let from_there = move |tx: &mut Tx<'_>| {
        let hash = save_file(tx, &store, b"# Theirs", Who::User, "upload")?;
        let mut theirs: Value = serde_json::from_str(&manifest(tx.connection(), artifact, 1)?.1.json)?;
        theirs["files"][0]["sha256"] = hash.hash.to_string().into();
        theirs["files"][0]["size"] = 8.into();
        let (manifest, artifact) = (theirs.to_string(), Some(artifact));
        keep_copy(tx, Copied { artifact, manifest, by: By::default(), agents: Rights::default() })
    };
    assert_eq!(world.run(from_there).await.unwrap().version, 2);
    let comment = NewComment { version: 2, place: None, text: "Theirs".into() };
    world.run(move |tx| comment_artifact(tx, User, artifact, comment)).await.unwrap();
    let first = json!({ "request": id, "artifact": artifact, "version": 1 });
    assert_eq!(heard(&world).await, [("artifact.published".into(), first)]);
}

#[tokio::test]
async fn a_message_counts_when_it_is_complete() {
    let mut world = World::new().await;
    world.catch_up().await;
    let client = world.serve().await;
    let id = world.ask(NewRequest { kind: Kind::Task, ..work("Add dark mode") }).await.unwrap();
    world.prepare().await;
    let turn = world.started().await.turn;
    world.reply(turn, "I will").await;
    assert_eq!(kinds(&world).await, [""; 0], "it may go on");
    world.finish(turn, "I have begun").await;
    let expected = [("message.sent".into(), json!({ "request": id }))];
    assert_eq!(heard(&world).await, expected);
    let shown = tool(&client, "get_request", json!({ "request": id })).await;
    assert_eq!((&shown["state"], &shown["last_message"]), (&json!("working"), &json!("I have begun")));

    // What the user talks about with the agent stays between them.
    let agent = world.load(id).await.request.agent;
    let private = NewMessage { text: "Between us".into(), ..NewMessage::default() };
    world.run(move |tx| send_message(tx, User, agent, private)).await.unwrap();
    let turn = world.started().await.turn;
    world.finish(turn, "Our secret").await;
    assert_eq!(heard(&world).await, expected);
    let shown = tool(&client, "get_request", json!({ "request": id })).await;
    assert!(!shown.to_string().contains("secret"), "{shown}");
}

#[tokio::test]
async fn a_message_belongs_to_the_request_that_its_turn_worked_on() {
    let mut world = World::new().await;
    world.catch_up().await;
    let (first, turn) = world.working("Go").await;
    let to = Some(world.load(first).await.request.agent);
    let second = world.ask(NewRequest { kind: Kind::Message, to, ..work("And then") }).await.unwrap();
    world.finish(turn, "First").await;
    let turn = world.started().await.turn;
    assert_eq!(heard(&world).await, [("message.sent".into(), json!({ "request": first }))]);
    world.finish(turn, "Second").await;
    assert_eq!(heard(&world).await[1..], [("message.sent".into(), json!({ "request": second }))]);
}
