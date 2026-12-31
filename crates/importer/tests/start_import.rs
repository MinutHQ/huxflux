use crate::support::{Earlier, World};
use huxflux_importer::{ImportState, NewImport, start_import};
use huxflux_kernel::{AgentId, MachineId};
use huxflux_policy::{Caller, Subject};
use serde_json::json;

#[tokio::test]
async fn only_the_user_starts_one_and_only_with_a_real_place() {
    let (world, earlier) = (World::new().await, Earlier::new());
    let good = world.from(&earlier);
    let agent = Caller::Agent(Subject { agent: AgentId::generate(), project: None });
    let cases = [
        (agent, good.clone(), "user_only"),
        (Caller::User, NewImport { folder: "huxflux".into(), ..good.clone() }, "invalid_folder"),
        (Caller::User, NewImport { machine: MachineId::generate(), ..good.clone() }, "machine_not_found"),
    ];
    for (caller, new, code) in cases {
        let refused = world.hub.write(move |tx| start_import(tx, caller, &new)).await;
        assert_eq!(refused.unwrap_err().code(), code);
    }
    world.start(&earlier).await;
    let second = world.hub.write(move |tx| start_import(tx, Caller::User, &good)).await;
    assert_eq!(second.unwrap_err().code(), "import_running");
}

#[tokio::test]
async fn it_says_how_far_it_is_and_how_it_ended() {
    let (world, earlier) = (World::new().await, Earlier::new());
    earlier.repository("app", json!({}));
    earlier.agent("one", "app", json!({}));
    earlier.task("task", json!({}));
    let last = world.import(&earlier).await;
    assert_eq!((last.state, last.done, last.total), (ImportState::Done, 3, 3));
    let counts = (last.imported.repositories, last.imported.conversations, last.imported.tasks);
    assert_eq!(counts, (1, 1, 1));
    assert_eq!((last.problem, last.odd), (None, vec![]));
    assert!(last.ended_at_ms.is_some());
    assert_eq!(world.hub.events_about("import").await.len(), 5, "the start, each of the three, and the end");
}

#[tokio::test]
async fn one_that_fails_says_why_and_can_be_started_again() {
    let (world, earlier) = (World::new().await, Earlier::new());
    earlier.run("UPDATE schema_version SET version = 39");
    let last = world.import(&earlier).await;
    assert_eq!(last.state, ImportState::Failed);
    assert!(last.problem.unwrap().contains("Update the earlier Huxflux"));
    earlier.run("UPDATE schema_version SET version = 41");
    let last = world.import(&earlier).await;
    assert_eq!((last.state, last.problem), (ImportState::Done, None));
}
