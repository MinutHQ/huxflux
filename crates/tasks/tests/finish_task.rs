use std::collections::{BTreeMap, BTreeSet};

use crate::support::{Player, User, as_agent, create, give, hub, join, run, state, titled};
use huxflux_access::{Rights, add_connection};
use huxflux_agents::{NewAgent, NewMessage, create_agent, held_talks, send_message};
use huxflux_kernel::{AgentId, MachineId, ProjectId};
use huxflux_policy::{Attempted, Caller};
use huxflux_profiles::Access;
use huxflux_tasks::{Assignee, NewTask, TaskState, finish_task};
use huxflux_testkit::Hub;
use huxflux_tools::Role;

#[tokio::test]
async fn only_the_user_can_say_that_it_is_done() {
    let hub = hub();
    let project = ProjectId::generate();
    let id = create(&hub, NewTask { project: Some(project), ..titled("x") }).await;
    let agent = Player::on(&hub, id).await.agent;
    let leader = join(&hub, agent, Role::Leader, project).await;
    for caller in [as_agent(agent), leader] {
        assert_eq!(run(&hub, move |tx| finish_task(tx, caller, id)).await, Err("user_only"));
    }
    run(&hub, move |tx| finish_task(tx, User, id)).await.unwrap();
    assert_eq!(state(&hub, id).await, TaskState::Done);
    assert_eq!(run(&hub, move |tx| finish_task(tx, User, id)).await, Err("wrong_state"));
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
        let bot = Caller::Outside(add_connection(tx, User, "helper", None, rights)?.0);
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

#[tokio::test]
async fn finished_work_lets_a_bot_and_a_worker_go_on() {
    let hub = hub();
    let agent = a_long_talk(&hub, hub.pair().await).await;
    let id = create(&hub, titled("x")).await;
    give(&hub, User, id, Assignee::Agent { agent }).await.unwrap();
    assert_eq!(hub.read(held_talks).await.len(), 1);
    run(&hub, move |tx| finish_task(tx, User, id)).await.unwrap();
    assert_eq!(hub.read(held_talks).await.len(), 0);
}
