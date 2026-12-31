//! Sandboxes at a service that costs money: none is forgotten, none is paid for twice, and all of them end.

use std::{sync::Arc, time::Duration};

use huxflux_machines::{authenticate, pair_machine};
use huxflux_policy::Caller;
use huxflux_profiles::{ProfileContent, update_profile};
use huxflux_protocol::{Isolation, Network};
use huxflux_sandboxes::{NewSandbox, Stage, admitted_machines, create_sandbox, remove_sandbox, run_sandbox};

use crate::support::{World, new};

const MINUTE: Duration = Duration::from_mins(1);

#[tokio::test]
async fn its_runner_comes_with_a_code_that_works_once() {
    let world = World::cloud();
    world.serve();
    world.create(None).await;
    let machine = world.until(|all| all[0].is_running).await[0].machine;
    let blueprint = world.kind.last();
    assert_eq!(blueprint.limits.isolation, Isolation::CloudSandbox);
    assert!(blueprint.token.is_none(), "a service could keep what it is given");
    let home = blueprint.home.unwrap();
    assert_eq!(home.hub.address, "https://hub.example");
    let code = home.code.unwrap().reveal().to_owned();
    let (paired, token) = world.come().await;
    let known = world.hub.read(move |connection| authenticate(connection, &token)).await;
    assert_eq!((paired, known.name.as_str()), (machine, "Box"));
    let again = world.hub.write(move |tx| pair_machine(tx, &code, "x")).await;
    assert_eq!(again.unwrap_err().code(), "invalid_code");
    world.look().await;
    world.kind.asked();
    world.clock.advance(MINUTE * 4);
    world.look().await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(world.kind.asked(), Vec::<String>::new(), "its runner came, so it is left alone");
}

#[tokio::test]
async fn a_lost_answer_does_not_make_a_second_one() {
    let world = World::cloud();
    world.kind.lose_answers(true);
    world.serve();
    world.create(None).await;
    world.until(|all| all[0].problem.is_some()).await;
    world.kind.lose_answers(false);
    world.look().await;
    let all = world.until(|all| all[0].problem.is_none() && all[0].is_running).await;
    assert_eq!((all.len(), world.kind.count()), (1, 1));
}

#[tokio::test]
async fn it_stays_in_the_list_until_nothing_is_left_to_pay_for() {
    let world = World::cloud();
    world.serve();
    let id = world.create(None).await;
    world.until(|all| all[0].is_running).await;
    world.kind.keep_unsaved(Some("Nobody saves this."));
    world.kind.fail(Some("Not now."));
    world.hub.write(move |tx| remove_sandbox(tx, Caller::User, id, false)).await.unwrap();
    let all = world.until(|all| all[0].problem.is_some()).await;
    assert!(
        all[0].stage == Stage::Removed && all[0].problem.as_ref().unwrap().contains("cost money"),
        "{all:?}"
    );
    let start = world.hub.write(move |tx| run_sandbox(tx, Caller::User, id, true)).await;
    assert_eq!(start.unwrap_err().code(), "sandbox_not_found");
    world.kind.fail(None);
    world.look().await;
    world.until(<[_]>::is_empty).await;
    assert_eq!(world.kind.count(), 0);
}

#[tokio::test]
async fn an_unknown_state_is_never_taken_for_an_empty_one() {
    let world = World::cloud();
    world.serve();
    world.create(None).await;
    world.until(|all| all[0].is_running).await;
    world.kind.asked();
    world.kind.go_blind(true);
    world.look().await;
    let all = world.until(|all| all[0].problem.is_some()).await;
    assert!(all[0].is_running && all[0].problem.as_ref().unwrap().contains("may still run"), "{all:?}");
    assert_eq!(world.kind.asked(), Vec::<String>::new());
    world.kind.go_blind(false);
    world.look().await;
    world.until(|all| all[0].problem.is_none()).await;
    assert_eq!(world.kind.count(), 1);
}

#[tokio::test]
async fn a_runner_that_comes_during_a_slow_look_is_not_replaced() {
    let world = World::cloud();
    world.serve();
    world.create(None).await;
    world.until(|all| all[0].is_running).await;
    let look = world.kind.be_slow();
    world.look().await;
    look.was_asked.notified().await;
    world.come().await;
    world.clock.advance(MINUTE * 50);
    // Whatever this look and the one after it wrongly do has happened once a later one asks.
    let next = world.kind.be_slow();
    look.may_answer.notify_one();
    world.look().await;
    next.was_asked.notified().await;
    let last = world.kind.be_slow();
    next.may_answer.notify_one();
    world.look().await;
    last.was_asked.notified().await;
    assert_eq!(world.kind.asked(), ["start new"], "another one would end what its agents do");
}

#[tokio::test]
async fn it_warns_saves_the_work_and_ends_with_its_time() {
    let world = World::cloud();
    world.serve();
    let kinds = world.kinds();
    let hour = NewSandbox { minutes: Some(60), ..new(None) };
    let id = world.hub.write(move |tx| create_sandbox(tx, Caller::User, &kinds, hour)).await.unwrap();
    let all = world.until(|all| all[0].is_running).await;
    let end = all[0].ends_at_ms.unwrap();
    world.come().await;
    assert_eq!((end - all[0].since_ms.unwrap(), world.kind.last().ends_at_ms), (3_600_000, Some(end)));
    world.clock.advance(MINUTE * 50);
    world.look().await;
    world.until(|all| all[0].stage == Stage::Ending && all[0].is_running).await;
    world.until_asked(&["start new", "try"]).await;
    world.look().await;

    world.clock.advance(MINUTE * 10);
    world.look().await;
    let all = world.until(|all| !all[0].is_running).await;
    assert!(all[0].stage == Stage::Over && !all[0].is_wanted && all[0].problem.is_none(), "{all:?}");
    assert_eq!(world.kind.asked(), ["save", "stop"]);
    assert!(all[0].is_saved);

    world.hub.write(move |tx| run_sandbox(tx, Caller::User, id, true)).await.unwrap();
    let all = world.until(|all| all[0].is_running).await;
    assert_eq!((all[0].stage, all[0].ends_at_ms), (Stage::Usual, Some(end + 3_600_000)));
}

#[tokio::test]
async fn one_that_vanishes_comes_back_but_gets_no_more_time() {
    let world = World::cloud();
    world.serve();
    world.create(None).await;
    let end = world.until(|all| all[0].is_running).await[0].ends_at_ms;
    world.clock.advance(MINUTE * 30);
    world.kind.vanish();
    world.look().await;
    world.until_asked(&["start new", "start new"]).await;
    assert_eq!(world.kind.last().ends_at_ms, end);
}

#[tokio::test]
async fn unsaved_work_keeps_it_running_but_not_after_its_time() {
    let world = World::cloud();
    world.serve();
    let id = world.create(None).await;
    world.until(|all| all[0].is_running).await;
    world.kind.keep_unsaved(Some("No access."));
    world.hub.write(move |tx| run_sandbox(tx, Caller::User, id, false)).await.unwrap();
    let all = world.until(|all| all[0].problem.is_some()).await;
    assert!(all[0].is_running && all[0].problem.as_ref().unwrap().contains("No access."), "{all:?}");
    world.clock.advance(MINUTE * 240);
    world.look().await;
    let all = world.until(|all| !all[0].is_running).await;
    assert!(all[0].at_risk.as_ref().unwrap().contains("No access.") && !all[0].is_saved, "{all:?}");
}

#[tokio::test]
async fn what_can_not_be_saved_at_the_end_is_said_before_it() {
    let world = World::cloud();
    world.serve();
    world.create(None).await;
    world.until(|all| all[0].is_running).await;
    world.come().await;
    world.kind.keep_unsaved(Some("No access."));
    world.clock.advance(MINUTE * 231);
    world.look().await;
    let all = world.until(|all| all[0].at_risk.is_some()).await;
    assert!(all[0].is_running && all[0].stage == Stage::Ending, "{all:?}");
    world.kind.keep_unsaved(None);
    world.look().await;
    world.until(|all| all[0].at_risk.is_none()).await;
}

#[tokio::test]
async fn if_the_user_wants_it_a_delete_waits_until_its_work_is_safe() {
    let world = World::cloud();
    world.save_on_delete().await;
    world.serve();
    let id = world.create(None).await;
    let machine = world.until(|all| all[0].is_running).await[0].machine;
    world.kind.keep_unsaved(Some("No access."));
    let delete = |discard| world.hub.write(move |tx| remove_sandbox(tx, Caller::User, id, discard));
    delete(false).await.unwrap();
    let all = world.until(|all| all[0].at_risk.is_some()).await;
    assert!(all[0].is_running && all[0].stage == Stage::Usual, "{all:?}");
    assert!(all[0].at_risk.as_ref().unwrap().contains("No access."));
    let machines = world.hub.read(huxflux_machines::machines).await;
    assert!(machines.iter().any(|one| one.id == machine), "its agents can go on");

    world.kind.keep_unsaved(None);
    world.kind.asked();
    delete(false).await.unwrap();
    world.until(<[_]>::is_empty).await;
    assert_eq!(world.kind.asked(), ["save", "remove"]);

    let id = world.create(None).await;
    world.until(|all| all[0].is_running).await;
    world.kind.keep_unsaved(Some("No access."));
    world.kind.asked();
    world.hub.write(move |tx| remove_sandbox(tx, Caller::User, id, true)).await.unwrap();
    world.until(<[_]>::is_empty).await;
    assert_eq!(world.kind.asked(), ["remove"]);
}

#[tokio::test]
async fn a_stopped_one_is_deleted_only_if_nothing_was_left_in_it() {
    for unsaved in [None, Some("Not here.")] {
        let world = World::cloud();
        world.save_on_delete().await;
        world.kind.keep_files();
        world.serve();
        let id = world.create(None).await;
        world.until(|all| all[0].is_running).await;
        world.kind.keep_unsaved(unsaved);
        world.kind.asked();
        world.hub.write(move |tx| run_sandbox(tx, Caller::User, id, false)).await.unwrap();
        let all = world.until(|all| !all[0].is_running).await;
        assert_eq!(all[0].is_saved, unsaved.is_none());
        let expected = ["look", "copy", "stop"];
        assert_eq!(world.kind.asked(), expected);
        world.kind.keep_unsaved(Some("Nobody there."));
        world.hub.write(move |tx| remove_sandbox(tx, Caller::User, id, false)).await.unwrap();
        if unsaved.is_none() {
            world.until(<[_]>::is_empty).await;
            continue;
        }
        let all = world.until(|all| all[0].at_risk.is_some()).await;
        assert!(all[0].at_risk.as_ref().unwrap().contains("Start it"), "{all:?}");
        world.hub.write(move |tx| run_sandbox(tx, Caller::User, id, true)).await.unwrap();
        let all = world.until(|all| all[0].is_running).await;
        assert_eq!((all[0].is_saved, &all[0].at_risk), (false, &None));
    }
}

#[tokio::test]
async fn without_a_way_to_the_hub_nothing_is_paid_for() {
    let world = World::cloud();
    world.kind.close_door(Some("Choose a relay."));
    world.serve();
    world.create(None).await;
    let all = world.until(|all| all[0].problem.is_some()).await;
    assert_eq!(all[0].problem.as_deref(), Some("Choose a relay."));
    assert_eq!((all[0].ends_at_ms, world.kind.count()), (None, 0));
}

#[tokio::test]
async fn it_stops_when_its_profile_asks_for_what_the_service_can_not_hold() {
    let world = World::cloud();
    let profile = world.profile(Network::Everything).await;
    world.serve();
    world.create(Some(profile)).await;
    world.until(|all| all[0].is_running).await;
    let network = Network::Hosts(vec!["nas.local".parse().unwrap()]);
    let content = ProfileContent { name: "Own".into(), network, ..Default::default() };
    world.hub.write(move |tx| update_profile(tx, Caller::User, profile, content)).await.unwrap();
    let all = world.until(|all| !all[0].is_running && all[0].problem.is_some()).await;
    assert!(all[0].problem.as_ref().unwrap().contains("isn't in your network"), "{all:?}");
}

#[tokio::test]
async fn a_plugin_that_is_off_is_not_forgotten() {
    let world = World::cloud();
    world.create(None).await;
    let plugins = world.serve_added();
    plugins.send_replace(vec![Arc::new(world.kind.clone())]);
    world.until(|all| all[0].is_running).await;
    plugins.send_replace(Vec::new());
    let all = world.until(|all| all[0].problem.is_some()).await;
    assert!(all[0].problem.as_ref().unwrap().contains("Turn it on"), "{all:?}");
    plugins.send_replace(vec![Arc::new(world.kind.clone())]);
    world.until(|all| all[0].problem.is_none() && all[0].is_running).await;
}

#[tokio::test]
async fn limits_that_it_can_not_hold_are_refused_before_it_is_made() {
    let world = World::cloud();
    let local = world.profile(Network::Hosts(vec!["nas.local".parse().unwrap()])).await;
    let kinds = world.kinds();
    let made = world.hub.write(move |tx| create_sandbox(tx, Caller::User, &kinds, new(Some(local)))).await;
    assert_eq!(made.unwrap_err().code(), "limits_unavailable");
    assert_eq!(world.all().await, []);
}

#[tokio::test]
async fn its_runner_may_come_until_it_has_stopped() {
    let world = World::cloud();
    let kinds = world.kinds();
    let id = world.hub.write(move |tx| create_sandbox(tx, Caller::User, &kinds, new(None))).await.unwrap();
    let machine = world.all().await[0].machine;
    assert_eq!(world.hub.read(admitted_machines).await, [machine], "before it is started");
    world.serve();
    world.until(|all| all[0].is_running).await;
    world.hub.write(move |tx| run_sandbox(tx, Caller::User, id, false)).await.unwrap();
    assert_eq!(world.hub.read(admitted_machines).await, [machine], "its work has to be saved");
    world.until(|all| !all[0].is_running).await;
    assert_eq!(world.hub.read(admitted_machines).await, []);
    world.hub.write(move |tx| run_sandbox(tx, Caller::User, id, true)).await.unwrap();
    assert_eq!(world.hub.read(admitted_machines).await, [machine]);
    world.hub.write(move |tx| remove_sandbox(tx, Caller::User, id, true)).await.unwrap();
    assert_eq!(world.hub.read(admitted_machines).await, []);
}
