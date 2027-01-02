//! From the user's choice to what the machine is told.

use std::sync::Arc;

use crate::support::{create, hub, lead, new_agent, prepare, ready_agent, say};
use huxflux_agents::{NewAgent, NewCopy, access, copy_agent, create_agent, machine_routes, reach};
use huxflux_kernel::SandboxId;
use huxflux_policy::{Attempted, Caller, Scope};
use huxflux_profiles::{
    Access, CredentialContent, NewCredential, ProfileContent, SentAs, create_credential, create_profile,
    set_access, update_credential, update_profile,
};
use huxflux_protocol::{
    AccessLevel, AccessWay, Browser, KnownAccess, Limits, MACHINE_ACCESS, Network, RunsIn, START_TURN,
    StartTurn,
};
use huxflux_sandboxes::{
    Abilities, Blueprint, Found, Kinds, NewSandbox, SandboxKind, create_sandbox, sandboxes,
};
use huxflux_testkit::Hub;

const FULL: Access =
    Access { runs_in: RunsIn::Machine, level: AccessLevel::Full, profile: None, browser: Browser::None };
const SANDBOX: Access = Access {
    runs_in: RunsIn::LocalSandbox,
    level: AccessLevel::Limited,
    profile: None,
    browser: Browser::None,
};

async fn choose(hub: &Hub, scope: Scope, access: Access) {
    hub.write(move |tx| set_access(tx, Caller::User, scope, Some(access))).await.unwrap();
}

#[tokio::test]
async fn every_turn_starts_with_what_applies_then() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    say(&hub, agent, "one").await;
    let (_, first) = runner.expect::<StartTurn>(START_TURN).await;
    assert_eq!(
        (first.limits.runs_in, first.limits.level),
        (RunsIn::Machine, AccessLevel::Limited),
        "without any choice"
    );
    assert!(matches!(first.limits.network, Network::Hosts(hosts) if !hosts.is_empty()));

    choose(&hub, Scope::Agent(agent), FULL).await;
    assert_eq!(hub.read(move |connection| reach(connection, agent)).await, Limits::full(RunsIn::Machine));
    let about = hub.read(move |connection| access(connection, agent)).await;
    assert_eq!((about.chosen, about.applies), (Some(FULL), FULL));
    assert!(about.meaning[0].contains("everything that you can"));
}

#[tokio::test]
async fn a_worker_never_gets_more_than_its_leader_has() {
    let hub = hub();
    let machine = hub.pair().await;
    let leader = create(&hub, Caller::User, machine).await;
    let caller = lead(&hub, leader).await;
    let more = NewAgent { access: Some(FULL), ..new_agent(machine, "more") };
    let refused = hub.write(move |tx| create_agent(tx, caller, more)).await.unwrap_err();
    assert_eq!(refused.code(), "more_access");

    choose(&hub, Scope::Default, FULL).await;
    choose(&hub, Scope::Agent(leader), SANDBOX).await;
    let worker = create(&hub, caller, machine).await;
    let limits = hub.read(move |connection| reach(connection, worker)).await;
    assert_eq!(limits.runs_in, RunsIn::LocalSandbox);
}

#[tokio::test]
async fn a_machine_that_can_not_limit_agents_gets_none() {
    let hub = hub();
    let machine = hub.pair().await;
    let mut runner = hub.connect(machine).await;
    let problem = Some("Install bubblewrap.".to_owned());
    let ways = vec![AccessWay {
        runs_in: RunsIn::Machine,
        level: AccessLevel::Limited,
        problem,
        warning: None,
        browser_warning: None,
    }];
    runner.say(MACHINE_ACCESS, &KnownAccess { ways }).await;
    let new = new_agent(machine, "worker");
    let refused = hub.write(move |tx| create_agent(tx, Caller::User, new)).await.unwrap_err();
    assert_eq!((refused.code(), refused.to_string().contains("Install")), ("limits_unavailable", true));

    let new = NewAgent { access: Some(FULL), ..new_agent(machine, "worker") };
    let started = hub.write(move |tx| create_agent(tx, Caller::User, new)).await.unwrap();
    assert!(matches!(started, Attempted::Done(_)));
    prepare(&mut runner).await;
}

#[tokio::test]
async fn a_copy_has_the_limits_of_the_original() {
    let hub = hub();
    let machine = hub.pair().await;
    let agent = create(&hub, Caller::User, machine).await;
    choose(&hub, Scope::Default, FULL).await;
    choose(&hub, Scope::Agent(agent), SANDBOX).await;
    let new = || NewCopy { before: None, after: None, files: false, name: None };
    let copied = hub.write(move |tx| copy_agent(tx, Caller::User, agent, new())).await.unwrap();
    let limits = hub.read(move |connection| reach(connection, copied)).await;
    assert_eq!(limits.runs_in, RunsIn::LocalSandbox);

    let mut runner = hub.connect(machine).await;
    let ways = vec![AccessWay {
        runs_in: RunsIn::LocalSandbox,
        level: AccessLevel::Limited,
        problem: Some("No Docker.".into()),
        warning: None,
        browser_warning: None,
    }];
    runner.say(MACHINE_ACCESS, &KnownAccess { ways }).await;
    let refused = hub.write(move |tx| copy_agent(tx, Caller::User, agent, new())).await.unwrap_err();
    assert_eq!(refused.code(), "limits_unavailable");
}

#[tokio::test]
async fn a_machine_gets_a_credential_only_while_its_agents_may_use_it() {
    let hub = hub();
    let (machine, token) = hub.pair_with_token().await;
    let (_, other) = hub.pair_with_token().await;
    let agent = create(&hub, Caller::User, machine).await;
    let hosts = vec!["api.example.com".parse().unwrap()];
    let content =
        CredentialContent { name: "A".into(), hosts, sent_as: SentAs::Bearer, variables: Vec::new() };
    let hidden = content.clone();
    let new = NewCredential { content, secret: Some("s3cret".into()) };
    let id = hub.write(move |tx| create_credential(tx, Caller::User, new)).await.unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let app = machine_routes().with_state(huxflux_web::Web::new(hub.store.clone()));
    tokio::spawn(async move { axum::serve(listener, app).await });
    let get = async |token: &str| {
        let client = huxflux_testkit::Client::new(&url, Some(token.into()));
        let path = format!("/v1/credentials/{id}/header");
        client.send(reqwest::Method::GET, &path, &serde_json::Value::Null).await
    };
    assert_eq!(get(&token).await.0, 403, "nobody has it");

    let profile = ProfileContent { name: "A".into(), credentials: vec![id], ..ProfileContent::default() };
    let profile = hub.write(move |tx| create_profile(tx, Caller::User, profile)).await.unwrap();
    choose(
        &hub,
        Scope::Agent(agent),
        Access {
            runs_in: RunsIn::Machine,
            level: AccessLevel::Limited,
            profile: Some(profile),
            browser: Browser::None,
        },
    )
    .await;
    let (status, header) = get(&token).await;
    assert_eq!((status.as_u16(), &header["value"]), (200, &serde_json::json!("Bearer s3cret")));
    assert_eq!((get(&other).await.0.as_u16(), get("wrong").await.0.as_u16()), (403, 401));

    // In a sandbox, someone else adds it.
    hub.write(move |tx| {
        let sql = "INSERT INTO sandboxes (id, machine, name, kind, image, is_wanted) VALUES (?1, ?2, '', '', '', 1)";
        let id = SandboxId::generate().to_string();
        tx.connection().execute(sql, [id, machine.to_string()])?;
        Ok(())
    })
    .await
    .unwrap();
    assert_eq!(get(&token).await.0, 403);
    let sent_as = SentAs::Variable { name: "DB_PASSWORD".into() };
    let readable = CredentialContent { hosts: Vec::new(), sent_as, ..hidden.clone() };
    for (content, status) in [(readable, 200), (hidden, 403)] {
        let new = NewCredential { content, secret: None };
        hub.write(move |tx| update_credential(tx, Caller::User, id, new)).await.unwrap();
        assert_eq!(get(&token).await.0, status, "only what programs are meant to read gets in");
    }
    hub.write(|tx| Ok(tx.connection().execute("DELETE FROM sandboxes", [])?)).await.unwrap();
    assert_eq!(get(&token).await.0, 200);

    // Without limits there is no proxy that could add it.
    choose(
        &hub,
        Scope::Agent(agent),
        Access {
            runs_in: RunsIn::Machine,
            level: AccessLevel::Full,
            profile: Some(profile),
            browser: Browser::None,
        },
    )
    .await;
    assert_eq!(get(&token).await.0, 403);
}

#[tokio::test]
async fn an_agent_works_in_a_sandbox_only_while_that_can_not_reach_more() {
    let hub = hub();
    let content = |network| ProfileContent { name: "A".into(), network, ..ProfileContent::default() };
    let nothing = content(Network::Nothing);
    let profile = hub.write(move |tx| create_profile(tx, Caller::User, nothing)).await.unwrap();
    let kinds = Kinds::new(vec![Arc::new(NoKind(Abilities::local()))]);
    let new = NewSandbox {
        name: "Box".into(),
        kind: "none".into(),
        image: "image".into(),
        level: AccessLevel::Limited,
        profile: Some(profile),
        minutes: None,
        pause_minutes: None,
    };
    hub.write(move |tx| create_sandbox(tx, Caller::User, &kinds, new)).await.unwrap();
    let machine = hub.read(sandboxes).await[0].machine;

    let own = Access {
        runs_in: RunsIn::LocalSandbox,
        level: AccessLevel::Limited,
        profile: Some(profile),
        browser: Browser::None,
    };
    choose(&hub, Scope::Default, own).await;
    let agent = create(&hub, Caller::User, machine).await;
    let mut runner = hub.connect(machine).await;
    prepare(&mut runner).await;

    let everything = content(Network::Everything);
    hub.write(move |tx| update_profile(tx, Caller::User, profile, everything)).await.unwrap();
    choose(&hub, Scope::Agent(agent), SANDBOX).await;
    say(&hub, agent, "one").await;
    let read = |connection: &rusqlite::Connection| {
        Ok(connection.query_row("SELECT failure_code FROM agents_turns", [], |row| row.get(0))?)
    };
    let failure: Option<String> = hub.read(read).await;
    assert_eq!(failure.as_deref(), Some("sandbox_reaches_more"));
    choose(&hub, Scope::Default, SANDBOX).await;
    let new = new_agent(machine, "other");
    let refused = hub.write(move |tx| create_agent(tx, Caller::User, new)).await.unwrap_err();
    assert_eq!(refused.code(), "sandbox_reaches_more");
}

pub(crate) struct NoKind(pub(crate) Abilities);

#[async_trait::async_trait]
impl SandboxKind for NoKind {
    fn abilities(&self) -> Abilities {
        self.0.clone()
    }

    fn name(&self) -> &'static str {
        "none"
    }

    fn title(&self) -> &'static str {
        "None"
    }

    async fn check(&self) -> Result<(), String> {
        Ok(())
    }

    async fn start(&self, _: &Blueprint) -> huxflux_kernel::Result<()> {
        Ok(())
    }

    async fn stop(&self, _: SandboxId) -> huxflux_kernel::Result<()> {
        Ok(())
    }

    async fn remove(&self, _: SandboxId) -> huxflux_kernel::Result<()> {
        Ok(())
    }

    async fn list(&self) -> huxflux_kernel::Result<Vec<Found>> {
        Ok(Vec::new())
    }
}
