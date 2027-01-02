//! What changes at once after the user's merge, and what the queue makes of one that ends later.

use std::collections::{BTreeMap, BTreeSet};

use crate::{
    merge::{merge, order, ready},
    support::{MINUTE, World, blocker, comment, open},
};
use huxflux_access::{Rights, add_connection};
use huxflux_agents::{NewAgent, NewMessage, create_agent, held_talks, send_message};
use huxflux_kernel::{AgentId, MachineId, Result};
use huxflux_policy::{Attempted, Caller};
use huxflux_profiles::Access;
use huxflux_pulls::{
    CheckState, ChecksState, CodeHosts, MergeProgress, Pull, PullAddress, PullState, Queue, Reason,
    link_pull, merge_pull, pulls_of,
};
use huxflux_store::{NewEvent, Tx};
use huxflux_testkit::Hub;

/// Stands for the features that go on after a merge.
fn note(tx: &mut Tx<'_>, agent: AgentId, commits: &[String]) -> Result<()> {
    let (topic, data) = (format!("agent:{agent}"), serde_json::json!(commits));
    tx.publish(NewEvent { topic, kind: "test.all_merged".into(), actor: None, data })
}

fn hosts(world: &World) -> CodeHosts {
    world.hosts().with_after_merge(note)
}

async fn times_noted(world: &World, agent: AgentId) -> usize {
    let events = world.hub.events_about(&format!("agent:{agent}")).await;
    events.iter().filter(|kind| *kind == "test.all_merged").count()
}

#[tokio::test]
async fn everything_changes_before_the_host_is_read_again() {
    let (mut world, worker, id) = ready().await;
    world.host.change(1, |details| {
        details.merge.reasons = vec![Reason::Conflicts];
        details.comments = vec![comment("late", "ann", &world.clock)];
    });
    world.host.check(1, "test", CheckState::Failed);
    world.hub.write(move |tx| huxflux_pulls::refresh_pull(tx, Caller::User, id)).await.ok();
    world.pass(MINUTE).await;
    let before = world.pull(1).await;
    assert_eq!((before.checks, before.attention.is_empty()), (ChecksState::Failed, false));
    world.told(worker).await;

    world.host.requests();
    merge(&world, id, order("c1")).await.unwrap();
    let after = world.pull(1).await;
    assert_eq!(after.summary.unwrap().state, PullState::Merged);
    assert_eq!(after.attention, []);
    let requests = world.host.requests();
    assert!(!requests.iter().any(|request| request.starts_with("details")), "{requests:?}");
    let changes = world.hub.events_about(&format!("pull:{id}")).await;
    assert_eq!(changes.last().unwrap(), "pull.changed");

    world.pass(MINUTE * 60).await;
    world.assert_not_told().await;
    assert_eq!(world.waiting(worker).await, 0, "the agent doesn't hear about it");
}

#[tokio::test]
async fn an_older_answer_does_not_open_it_again() {
    let (world, _, id) = ready().await;
    let mut old = world.host.details_of_now();
    // The clocks of the hub and the host can differ.
    old[0].summary.updated_at_ms += 5000;
    merge(&world, id, order("c1")).await.unwrap();
    world.host.repeat(Some(old));
    world.pass(MINUTE).await;
    world.hub.write(move |tx| huxflux_pulls::refresh_pull(tx, Caller::User, id)).await.unwrap();
    world.settle().await;
    assert_eq!(world.pull(1).await.summary.unwrap().state, PullState::Merged);
}

#[tokio::test]
async fn others_hear_of_it_once_and_only_when_nothing_of_the_agent_is_open() {
    let (mut world, worker, first) = ready().await;
    world.host.put(open(2, "b", "c2", &world.clock));
    world.publish(worker, "b", "c2").await;
    world.settle().await;
    let (store, hosts) = (world.hub.store.clone(), hosts(&world));
    merge_pull(&store, &hosts, Caller::User, first, order("c1")).await.unwrap();
    assert_eq!(times_noted(&world, worker.agent).await, 0);
    let second = world.id(2).await;
    for _ in 0..2 {
        merge_pull(&store, &hosts, Caller::User, second, order("c2")).await.unwrap();
    }
    assert_eq!(times_noted(&world, worker.agent).await, 1);
}

#[tokio::test]
async fn a_merge_that_ends_later_counts_as_the_users_too() {
    let (mut world, worker, id) = ready().await;
    world.queue = Queue::new(world.hub.store.clone(), world.host.clone()).with_after_merge(Some(note));
    world.host.rules(1, |rules| rules.blockers = vec![blocker(Reason::MergeQueue, None)]);
    let hosts = hosts(&world);
    let outcome = merge_pull(&world.hub.store, &hosts, Caller::User, id, order("c1")).await.unwrap();
    assert_eq!(outcome.progress, MergeProgress::Queued);
    world.host.change(1, |details| details.merge.is_queued = true);
    let again = merge(&world, id, order("c1")).await.unwrap();
    assert_eq!(again.progress, MergeProgress::Queued);
    world.pass(MINUTE * 5).await;
    assert_eq!(world.pull(1).await.user_merge.unwrap().progress, MergeProgress::Queued);
    assert_eq!(times_noted(&world, worker.agent).await, 0);

    world.host.close(1, PullState::Merged);
    world.pass(MINUTE * 60).await;
    assert_eq!(world.pull(1).await.user_merge.unwrap().progress, MergeProgress::Merged);
    assert_eq!(times_noted(&world, worker.agent).await, 1);
}

#[tokio::test]
async fn one_that_left_the_queue_is_no_longer_shown_as_queued() {
    let (world, _, id) = ready().await;
    world.host.rules(1, |rules| rules.blockers = vec![blocker(Reason::MergeQueue, None)]);
    merge(&world, id, order("c1")).await.unwrap();
    world.host.update(1, |details| details.merge.is_queued = false);
    world.pass(MINUTE * 60).await;
    assert!(world.pull(1).await.user_merge.is_none());
}

#[tokio::test]
async fn somebody_elses_merge_of_other_work_is_not_the_users() {
    let (world, _, id) = ready().await;
    let patience = world.hosts().with_patience(std::time::Duration::ZERO);
    world.host.rules(1, |rules| rules.pending = 9);
    merge_pull(&world.hub.store, &patience, Caller::User, id, order("c1")).await.unwrap();
    world.host.update(1, |details| details.summary.commit = "c2".into());
    world.host.close(1, PullState::Merged);
    world.pass(MINUTE * 60).await;
    assert!(world.pull(1).await.user_merge.is_none());
}

#[tokio::test]
async fn open_ones_come_first() {
    let (mut world, worker, first) = ready().await;
    for (number, line) in [(2, "b"), (3, "c")] {
        let commit = format!("c{number}");
        world.host.put(open(number, line, &commit, &world.clock));
        world.publish(worker, line, &commit).await;
        world.settle().await;
    }
    let numbers = async |world: &World| -> Vec<u64> {
        let all = world.hub.read(move |connection| pulls_of(connection, worker.agent)).await;
        all.iter().map(|pull| pull.number).collect()
    };
    assert_eq!(numbers(&world).await, [3, 2, 1]);
    let third = world.id(3).await;
    merge(&world, third, order("c3")).await.unwrap();
    assert_eq!(numbers(&world).await, [2, 1, 3]);
    merge(&world, first, order("c1")).await.unwrap();
    assert_eq!(numbers(&world).await, [2, 3, 1]);
}

/// Of a bot and its worker. They have written as much as they may, and the next message waits.
async fn a_long_talk(hub: &Hub, machine: MachineId) -> AgentId {
    let rights = Rights {
        repositories: BTreeSet::new(),
        machines: BTreeSet::from([machine]),
        harnesses: BTreeSet::from(["claude".into()]),
        access: Access::default(),
        workers: 1,
        tokens: 100,
        projects: false,
        answers_permissions: false,
        callbacks: BTreeSet::new(),
    };
    let said = || NewMessage { text: "go".into(), ..NewMessage::default() };
    let new = NewAgent {
        account: None,
        name: None,
        message: Some(said()),
        harness: "claude".into(),
        machine,
        repository: None,
        base: None,
        direct: false,
        project: None,
        access: None,
        settings: BTreeMap::new(),
    };
    let start = hub.write(move |tx| {
        let bot = Caller::Outside(add_connection(tx, Caller::User, "helper", None, rights)?.0);
        let Attempted::Done(agent) = create_agent(tx, bot, new)? else { panic!() };
        for _ in 0..10 {
            send_message(tx, bot, agent, said())?;
        }
        Ok(agent)
    });
    let agent = start.await.unwrap();
    assert_eq!(hub.read(held_talks).await.len(), 1);
    agent
}

async fn link_first(world: &World, agent: AgentId) {
    let Pull { host, repository, number, .. } = world.pull(1).await;
    let address = PullAddress { host, repository, number };
    world.hub.write(move |tx| link_pull(tx, Caller::User, agent, address)).await.unwrap();
}

#[tokio::test]
async fn a_merge_lets_a_bot_and_a_worker_go_on() {
    let (world, _, id) = ready().await;
    let agent = a_long_talk(&world.hub, world.machine).await;
    link_first(&world, agent).await;
    assert_eq!(world.hub.read(held_talks).await.len(), 1);
    merge(&world, id, order("c1")).await.unwrap();
    assert_eq!(world.hub.read(held_talks).await.len(), 0);
}

#[tokio::test]
async fn a_merge_at_the_host_lets_them_go_on_too() {
    let (world, _, _) = ready().await;
    let agent = a_long_talk(&world.hub, world.machine).await;
    link_first(&world, agent).await;
    world.pass(MINUTE * 60).await;
    assert_eq!(world.hub.read(held_talks).await.len(), 1);
    world.host.change(1, |details| details.summary.state = PullState::Merged);
    world.pass(MINUTE * 60).await;
    assert_eq!(world.hub.read(held_talks).await.len(), 0);
}
