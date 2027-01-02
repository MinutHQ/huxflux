//! The setup script of a repository, and the messages that wait for it.

use crate::support::{hub, new_agent, prepare, say, start};
use huxflux_agents::{NewAgent, create_agent, reach};
use huxflux_kernel::{AgentId, CommandId};
use huxflux_policy::{Attempted, Caller::User};
use huxflux_protocol::{RUN_SETUP, RunSetup, SetupDone};
use huxflux_testkit::{Hub, Runner};
use huxflux_workspaces::{SetupScript, add_repository, set_setup_script};

async fn agent_with_script(hub: &Hub, wait: bool) -> (AgentId, Runner, CommandId, RunSetup) {
    let machine = hub.pair().await;
    let make = move |tx: &mut huxflux_store::Tx<'_>| {
        let repository = add_repository(tx, User, "app", Some("https://example.com/app.git"))?;
        set_setup_script(tx, User, repository, SetupScript { script: "install".into(), wait })?;
        create_agent(tx, User, NewAgent { repository: Some(repository), ..new_agent(machine, "worker") })
    };
    let Attempted::Done(agent) = hub.write(make).await.unwrap() else { panic!("not allowed") };
    say(hub, agent, "first").await;
    let mut runner = hub.connect(machine).await;
    prepare(&mut runner).await;
    let (command, run) = runner.expect::<RunSetup>(RUN_SETUP).await;
    (agent, runner, command, run)
}

#[tokio::test]
async fn the_first_message_waits_until_it_has_ended() {
    for exit in [Some(0), Some(1), None] {
        let hub = hub();
        let (agent, mut runner, command, run) = agent_with_script(&hub, true).await;
        assert_eq!(run.limits, hub.read(move |connection| reach(connection, agent)).await);
        assert_eq!(runner.pending().await, []);
        runner.done(command, &SetupDone { exit, output: String::new() }).await;
        start(&mut runner, "first").await;
    }
}

#[tokio::test]
async fn the_user_can_choose_not_to_wait() {
    let hub = hub();
    let (_, mut runner, ..) = agent_with_script(&hub, false).await;
    start(&mut runner, "first").await;
}
