//! Where an agent works, as a list shows it.

use huxflux_agents::{NewAgent, agents, create_agent};
use huxflux_policy::{Attempted, Caller};
use huxflux_protocol::{WORKSPACE_LINE, WorkspaceLine};
use huxflux_workspaces::add_repository;

use crate::support::{create, hub, load, new_agent};

#[tokio::test]
async fn a_list_says_which_repository_and_line_an_agent_works_on() {
    let hub = hub();
    let machine = hub.pair().await;
    let mut runner = hub.connect(machine).await;
    let url = Some("https://example.com/app.git");
    let repository = hub.write(move |tx| add_repository(tx, Caller::User, "app", url)).await.unwrap();
    let new = NewAgent { repository: Some(repository), ..new_agent(machine, "with") };
    let created = hub.write(move |tx| create_agent(tx, Caller::User, new)).await.unwrap();
    let Attempted::Done(with) = created else { panic!("{created:?}") };
    let without = create(&hub, Caller::User, machine).await;

    let workspace = load(&hub, with).await.workspace;
    let line = WorkspaceLine { workspace, line: Some("fix/map".into()), operation: None };
    runner.say(WORKSPACE_LINE, &line).await;
    let listed = hub.read(agents).await;
    for (agent, name, line) in [(with, Some("app"), Some("fix/map")), (without, None, None)] {
        let alone = load(&hub, agent).await;
        assert!(listed.contains(&alone), "a list says the same");
        assert_eq!(
            (alone.repository.as_ref().map(|one| one.name.as_str()), alone.line.as_deref()),
            (name, line)
        );
    }
}
