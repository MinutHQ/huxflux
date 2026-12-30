use crate::support::{MINUTE, User, World, labelled};
use huxflux_tasks::{Progress, TaskChange, change_task, finish_task};
use huxflux_trackers::{Sends, unlink_issue};

#[tokio::test]
async fn both_go_their_own_way() {
    let world = World::with(vec![labelled("agent")], Sends::default()).await;
    world.settle().await;
    let id = world.add(crate::support::named("WEB-1")).await.unwrap();
    world.run(move |tx| unlink_issue(tx, User, id)).await.unwrap();
    world.run(move |tx| finish_task(tx, User, id)).await.unwrap();
    world.own.change("id-1", |issue| issue.title = "New".into());
    world.pass(20 * MINUTE).await;
    assert_eq!(world.own.progress("id-1"), Progress::Open);
    assert_eq!(world.titles().await, ["Issue 2", "Issue 3"], "a filter doesn't bring it back");
    assert_eq!(world.task(id).await.task.title, "Issue 1");
    // The text is the user's to change again, but still from outside.
    let change = TaskChange { text: Some("Mine".into()), ..TaskChange::default() };
    world.run(move |tx| change_task(tx, User, id, change)).await.unwrap();
    assert!(world.task(id).await.task.issue.unwrap().wrote_text);
    assert_eq!(world.run(move |tx| unlink_issue(tx, User, id)).await, Err("no_issue"));
}
