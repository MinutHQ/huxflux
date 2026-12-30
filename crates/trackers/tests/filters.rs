//! Issues that match a filter become tasks.

use crate::support::{Fault, MINUTE, World, labelled};
use huxflux_kernel::{ProjectId, RepositoryId};
use huxflux_tasks::{Progress, RepositoryChoice, tasks};
use huxflux_trackers::{Filter, Sends, TrackerErrorKind};

#[tokio::test]
async fn all_pages_are_read_and_later_only_what_changed() {
    let world = World::with(vec![labelled("agent")], Sends::default()).await;
    world.settle().await;
    assert_eq!(world.titles().await, ["Issue 1", "Issue 2", "Issue 3"]);
    let searched = |asked: Vec<String>| -> Vec<String> {
        asked.into_iter().filter(|asked| asked.starts_with("matching")).collect()
    };
    assert_eq!(searched(world.own.asked()), ["matching all 0", "matching all 2"]);
    world.own.add(4);
    world.pass(5 * MINUTE).await;
    // Five minutes, and two in case the clocks differ.
    assert_eq!(searched(world.own.asked()), ["matching 7 0", "matching 7 2"]);
    assert_eq!(world.titles().await.len(), 4);
}

#[tokio::test]
async fn a_filter_says_where_the_work_belongs() {
    let (into, repository) = (Some(ProjectId::generate()), Some(RepositoryId::generate()));
    let filter = Filter { into, repository, ..labelled("agent") };
    let world = World::with(vec![filter], Sends::default()).await;
    world.own.move_to("id-1", Progress::Done);
    world.own.change("id-2", |issue| issue.labels = vec!["Agent".into(), "other".into()]);
    world.settle().await;
    let all = world.hub.read(|connection| tasks(connection, &huxflux_tasks::Filter::default())).await;
    let found: Vec<_> = all.iter().map(|task| (task.title.as_str(), task.project)).collect();
    assert_eq!(found, [("Issue 3", into)], "the tracker found one that is done");
    assert_eq!((all[0].repository, &all[0].repository_choice), (repository, &Some(RepositoryChoice::ByUser)));
}

#[tokio::test]
async fn a_filter_that_the_tracker_refuses_is_shown_and_disturbs_nothing() {
    let world = World::with(vec![labelled("agent")], Sends::default()).await;
    world.settle().await;
    world.own.asked();
    world.own.fail(&[Fault::Error(TrackerErrorKind::Refused)]);
    let id = world.add(crate::support::named("WEB-1")).await.unwrap();
    world.clock.advance(5 * MINUTE);
    // Reading the links comes first, so the fault is for them.
    world.settle().await;
    assert!(world.connection().await.problem.is_some());
    world.pass(2 * MINUTE).await;
    assert_eq!(world.connection().await.problem, None);
    assert!(world.task(id).await.task.issue.unwrap().problem.is_none());
}

#[tokio::test]
async fn a_search_that_breaks_off_goes_on() {
    let world = World::with(vec![labelled("agent")], Sends::default()).await;
    world.queue.step(world.id).await.unwrap();
    world.queue.step(world.id).await.unwrap();
    assert_eq!(world.titles().await.len(), 2);
    while !world.own.asked().is_empty() {
        world.own.fail(&[Fault::Error(TrackerErrorKind::Unavailable)]);
        world.queue.step(world.id).await.unwrap();
        if world.connection().await.problem.is_some() {
            break;
        }
    }
    world.pass(MINUTE).await;
    assert_eq!(world.titles().await.len(), 3);
}
