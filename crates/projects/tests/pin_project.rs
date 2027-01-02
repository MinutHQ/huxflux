use crate::support::{Team, User, caller, run, worker};
use huxflux_policy::Caller;
use huxflux_projects::{pin_project, set_leader};

async fn pin(team: &Team, by: Caller, is_pinned: bool) -> Result<(), &'static str> {
    let id = team.id;
    run(&team.hub, move |tx| pin_project(tx, by, id, is_pinned)).await
}

#[tokio::test]
async fn a_pin_belongs_to_the_project_and_not_to_its_leader() {
    let team = Team::new(Some(2)).await;
    assert_eq!(team.load().await.pinned_at_ms, None);
    let leader = caller(&team.hub, team.leader).await;
    assert_eq!(pin(&team, leader, true).await, Err("user_only"));
    pin(&team, User, true).await.unwrap();
    let first = team.load().await.pinned_at_ms;
    assert!(first.is_some());
    pin(&team, User, true).await.unwrap();

    let machine = team.hub.pair().await;
    let (id, next) = (team.id, worker(&team.hub, machine, None).await);
    run(&team.hub, move |tx| set_leader(tx, User, id, next)).await.unwrap();
    let project = team.load().await;
    assert_eq!((project.leader, project.pinned_at_ms), (next, first));

    pin(&team, User, false).await.unwrap();
    assert_eq!(team.load().await.pinned_at_ms, None);
    let events = team.hub.events_about(&format!("project:{id}")).await;
    assert_eq!(events.iter().filter(|kind| *kind == "project.pinned_changed").count(), 2);
}
