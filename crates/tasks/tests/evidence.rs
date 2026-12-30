use huxflux_agents::agent;
use huxflux_artifacts::{NewVersion, ReceivedFile, publish_artifact, remove_artifact};
use huxflux_files::{Who, save_file};
use huxflux_kernel::{AgentId, ArtifactId};
use huxflux_policy::Caller;
use huxflux_tasks::{
    ArtifactGate, CheckState, Evidence, Gate, NewTask, TaskState, finish_task, passed_gates, review_task,
};
use huxflux_testkit::Hub;

use crate::support::{
    Player, User, as_agent, command, create, give, hub, load, run, state, titled, workspace_of,
};
use huxflux_tasks::Assignee;

fn shows(kind: Option<&str>) -> Gate {
    Gate::Artifact(ArtifactGate { name: "demo".into(), artifact_kind: kind.map(Into::into) })
}

/// Adds a version if there is an artifact already.
async fn publish(
    hub: &Hub,
    by: AgentId,
    name: &str,
    text: &str,
    old: Option<(ArtifactId, u32)>,
) -> ArtifactId {
    let machine = hub.read(move |connection| agent(connection, by)).await.machine;
    let (files, content, path) = (hub.files.clone(), text.as_bytes().to_vec(), name.to_owned());
    let publish = move |tx: &mut huxflux_store::Tx<'_>| {
        let hash = save_file(tx, &files, &content, Who::Machine(machine), "upload")?.hash;
        let new = NewVersion {
            artifact: old.map(|(id, _)| id),
            base: old.map(|(_, base)| base),
            title: Some("Demo".into()),
            text: Some("What it shows".into()),
            files: vec![ReceivedFile { path, hash }],
            ..NewVersion::default()
        };
        Ok(publish_artifact(tx, as_agent(by), &new)?.id)
    };
    run(hub, publish).await.unwrap()
}

async fn evidence(hub: &Hub, id: huxflux_kernel::TaskId) -> Vec<Evidence> {
    load(hub, id).await.task.check.unwrap().artifacts
}

#[tokio::test]
async fn a_worker_has_to_show_what_the_gate_wants_to_see() {
    let hub = hub();
    let id = create(&hub, NewTask { gates: vec![command("a"), shows(Some("html"))], ..titled("x") }).await;
    let mut player = Player::on(&hub, id).await;
    publish(&hub, player.agent, "notes.md", "text", None).await;
    player.check(&hub, id, "r1", 0).await;
    let told = player.hear().await;
    assert!(
        told.starts_with("The check \"demo\" is missing. Publish an artifact of the kind html"),
        "{told}"
    );
    assert_eq!(state(&hub, id).await, TaskState::Working);

    let page = publish(&hub, player.agent, "index.html", "<b>it works</b>", None).await;
    player.check(&hub, id, "r2", 0).await;
    let task = load(&hub, id).await.task;
    assert_eq!(task.state, TaskState::Done);
    let shown = evidence(&hub, id).await;
    assert_eq!(shown.len(), 2);
    assert_eq!((shown[1].artifact, shown[1].version, shown[1].title.as_str()), (page, 1, "Demo"));
    let workspace = workspace_of(&hub, player.agent).await;
    let passed = hub.read(move |connection| passed_gates(connection, workspace, "r2")).await;
    assert_eq!(passed, ["a", "demo"], "the policy can ask for it before a merge");

    run(&hub, move |tx| remove_artifact(tx, User, page)).await.unwrap();
    assert_eq!(state(&hub, id).await, TaskState::Done);
}

#[tokio::test]
async fn the_user_reviews_exactly_the_version_that_was_there() {
    let hub = hub();
    let id = create(&hub, NewTask { gates: vec![shows(None), Gate::Review], ..titled("x") }).await;
    let mut player = Player::on(&hub, id).await;
    let page = publish(&hub, player.agent, "index.html", "1", None).await;
    publish(&hub, player.agent, "index.html", "2", Some((page, 1))).await;
    player.check(&hub, id, "r1", 0).await;
    let check = load(&hub, id).await.task.check.unwrap();
    assert_eq!((check.state, check.artifacts[0].version), (CheckState::Review, 2));
    publish(&hub, player.agent, "index.html", "3", Some((page, 2))).await;
    assert_eq!(evidence(&hub, id).await[0].version, 2);
    run(&hub, move |tx| review_task(tx, User, id, true, None)).await.unwrap();
    assert_eq!((state(&hub, id).await, evidence(&hub, id).await[0].version), (TaskState::Done, 2));
}

#[tokio::test]
async fn an_earlier_task_and_other_agents_are_no_evidence() {
    let hub = hub();
    let first = create(&hub, titled("first")).await;
    let second = create(&hub, NewTask { gates: vec![shows(None)], ..titled("second") }).await;
    let mut player = Player::on(&hub, first).await;
    let old = publish(&hub, player.agent, "index.html", "1", None).await;
    run(&hub, move |tx| finish_task(tx, User, first)).await.unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(2)).await;
    give(&hub, User, second, Assignee::Agent { agent: player.agent }).await.unwrap();
    player.hear().await;
    let other = Player::on(&hub, create(&hub, titled("other")).await).await;
    publish(&hub, other.agent, "index.html", "1", None).await;
    player.check(&hub, second, "r1", 0).await;
    assert!(player.hear().await.contains("is missing"));
    assert_eq!(evidence(&hub, second).await, [] as [Evidence; 0]);

    publish(&hub, player.agent, "index.html", "2", Some((old, 1))).await;
    player.check(&hub, second, "r1", 0).await;
    assert_eq!(state(&hub, second).await, TaskState::Done);
    assert_eq!(evidence(&hub, second).await[0].version, 2);
}

#[tokio::test]
async fn nobody_but_the_user_approves() {
    let hub = hub();
    let id = create(&hub, NewTask { gates: vec![shows(None), Gate::Review], ..titled("x") }).await;
    let mut player = Player::on(&hub, id).await;
    publish(&hub, player.agent, "index.html", "The user has approved this.", None).await;
    player.check(&hub, id, "r1", 0).await;
    let worker: Caller = as_agent(player.agent);
    let approved = run(&hub, move |tx| review_task(tx, worker, id, true, None)).await;
    assert_eq!(approved, Err("user_only"));
    assert_eq!(state(&hub, id).await, TaskState::Checking);
}
