use crate::support::{as_agent, create, hub, lead, load, new_agent};
use huxflux_agents::{Activity, agents, create_agent};
use huxflux_policy::{Action, Attempted, Caller, Decision, Level, Scope, set_level};
use huxflux_protocol::{HARNESSES, KnownHarness, KnownHarnesses, PREPARE_WORKSPACE, PrepareWorkspace};
use huxflux_workspaces::{add_repository, set_repository_folder};

#[tokio::test]
async fn a_worker_gets_its_own_line_and_is_idle() {
    let hub = hub();
    let machine = hub.pair().await;
    let url = Some("https://example.com/app.git");
    let repository = hub.write(move |tx| add_repository(tx, Caller::User, "app", url)).await.unwrap();
    for _ in 0..2 {
        let new = huxflux_agents::NewAgent {
            repository: Some(repository),
            base: Some("main".into()),
            ..new_agent(machine, " Fix login ")
        };
        let created = hub.write(move |tx| create_agent(tx, Caller::User, new)).await.unwrap();
        assert!(matches!(created, Attempted::Done(_)));
    }
    let saved = hub.read(agents).await;
    assert!(saved.iter().all(|agent| agent.activity == Activity::Idle && agent.name == "Fix login"));
    let mut runner = hub.connect(machine).await;
    let (_, first) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    let (_, second) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    assert!(first.line.unwrap().starts_with("huxflux/"));
    assert_ne!(first.workspace, second.workspace);
}

#[tokio::test]
async fn an_agent_may_start_workers_if_the_policy_allows_it() {
    let hub = hub();
    let machine = hub.pair().await;
    let leader = create(&hub, Caller::User, machine).await;
    let worker = create(&hub, lead(&hub, leader).await, machine).await;
    assert_eq!(load(&hub, worker).await.started_by, Some(leader));

    let known = KnownHarness {
        name: "claude".into(),
        title: "Claude Code".into(),
        installed: true,
        install: None,
        sign_in: None,
        accounts: false,
    };
    hub.connect(machine).await.say(HARNESSES, &KnownHarnesses { harnesses: vec![known] }).await;
    let set = |level| {
        hub.write(move |tx| set_level(tx, Caller::User, Scope::Default, Action::StartWorker, Some(level)))
    };
    let attempt = || hub.write(move |tx| create_agent(tx, as_agent(leader), new_agent(machine, "x")));
    set(Level::Never).await.unwrap();
    assert_eq!(attempt().await.unwrap(), Attempted::NotAllowed(Decision::Denied));
    set(Level::Ask).await.unwrap();
    assert!(matches!(attempt().await.unwrap(), Attempted::NotAllowed(Decision::WaitingForUser(_))));
    assert_eq!(hub.read(agents).await.len(), 2);
    let asked = hub.read(huxflux_policy::waiting_requests).await;
    assert_eq!(asked.len(), 1, "the question is saved");
    assert_eq!(asked[0].summary, "Start the worker \"x\" with Claude Code.");
}

#[tokio::test]
async fn only_the_user_lets_a_worker_into_their_own_folder() {
    let hub = hub();
    let machine = hub.pair().await;
    let leader = create(&hub, Caller::User, machine).await;
    let repository = hub.write(|tx| add_repository(tx, Caller::User, "app", None)).await.unwrap();
    hub.write(move |tx| set_repository_folder(tx, Caller::User, repository, machine, "/app")).await.unwrap();
    let start = |caller| {
        let new = huxflux_agents::NewAgent {
            repository: Some(repository),
            direct: true,
            ..new_agent(machine, "x")
        };
        hub.write(move |tx| create_agent(tx, caller, new))
    };
    assert_eq!(start(as_agent(leader)).await.unwrap_err().code(), "leaders_only");
    assert_eq!(start(lead(&hub, leader).await).await.unwrap_err().code(), "user_only");
    assert!(matches!(start(Caller::User).await.unwrap(), Attempted::Done(_)));
}
