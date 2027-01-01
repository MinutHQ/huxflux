//! Imports that are repeated, interrupted, or meet work that is here already.

use std::collections::BTreeMap;

use crate::support::{Earlier, World};
use huxflux_agents::{NewAgent, create_agent};
use huxflux_importer::ImportState;
use huxflux_policy::Caller;
use huxflux_store::Tx;
use huxflux_workspaces::{WorkspaceState, add_repository, repositories, set_repository_folder, workspace};
use serde_json::json;

fn some(earlier: &Earlier, count: usize) {
    earlier.repository("app", json!({}));
    for number in 0..count {
        let id = format!("agent {number}");
        earlier.agent(&id, "app", json!({}));
        earlier.message(&id, "user", "Hello", 1, json!({}));
        earlier.task(&format!("task {number}"), json!({}));
    }
}

#[tokio::test]
async fn a_second_import_adds_only_what_is_new() {
    let (world, earlier) = (World::new().await, Earlier::new());
    some(&earlier, 2);
    world.import(&earlier).await;
    let before = world.agents().await;
    earlier.agent("later", "app", json!({ "parent_agent_id": "agent 0" }));
    let last = world.import(&earlier).await;
    assert_eq!((last.total, last.imported.conversations, last.imported.tasks), (1, 3, 2));
    let after = world.agents().await;
    assert_eq!(after[..2], before[..]);
    assert_eq!(after[2].started_by, Some(world.agent("agent 0").await.id));
    assert_eq!(world.hub.read(repositories).await.len(), 1);
}

/// A stop lets the running step finish, so each of these ends after another number of steps.
#[tokio::test]
async fn it_can_be_stopped_anywhere_and_goes_on() {
    let (world, earlier) = (World::new().await, Earlier::new());
    some(&earlier, 5);
    world.start(&earlier).await;
    let mut stops = 0;
    loop {
        let mut events = world.hub.store.subscribe();
        let (stop, ended) = world.serve();
        while events.recv().await.is_ok_and(|event| event.kind != "import.changed") {}
        stop.cancel();
        ended.await.unwrap();
        if world.last().await.state == ImportState::Done {
            break;
        }
        stops += 1;
        assert!(stops < 20, "each start should get further");
    }
    assert!(stops > 1);
    let mut names: Vec<_> = world.agents().await.into_iter().map(|agent| agent.name).collect();
    names.sort();
    assert_eq!(names, ["agent 0", "agent 1", "agent 2", "agent 3", "agent 4"]);
    let imported = world.last().await.imported;
    assert_eq!((imported.repositories, imported.conversations, imported.tasks), (1, 5, 5));
}

#[tokio::test]
async fn a_repository_that_is_here_already_is_used() {
    let (world, earlier) = (World::new().await, Earlier::new());
    let folder = earlier.repository("app", json!({ "setup_script": "earlier" }));
    earlier.agent("direct", "app", json!({ "no_worktree": 1 }));
    let machine = world.machine;
    let known = world.hub.write(|tx| add_repository(tx, Caller::User, "mine", None)).await.unwrap();
    let place = folder.clone();
    let direct = NewAgent {
        account: None,
        name: Some("Here first".into()),
        message: None,
        harness: "claude".into(),
        machine,
        repository: Some(known),
        base: None,
        project: None,
        direct: true,
        settings: BTreeMap::new(),
        access: None,
    };
    let set = move |tx: &mut Tx<'_>| {
        set_repository_folder(tx, Caller::User, known, machine, &place)?;
        create_agent(tx, Caller::User, direct).map(drop)
    };
    world.hub.write(set).await.unwrap();
    let last = world.import(&earlier).await;
    assert_eq!(last.odd.iter().map(|one| one.about.as_str()).collect::<Vec<_>>(), ["direct"]);
    let all = world.hub.read(repositories).await;
    assert_eq!(all.iter().map(|one| one.name.as_str()).collect::<Vec<_>>(), ["mine"]);
    let agent = world.agent("direct").await;
    let place = world.hub.read(move |connection| workspace(connection, agent.workspace)).await.unwrap();
    assert_eq!((place.state, place.repository), (WorkspaceState::Planned, Some(known)));
}
