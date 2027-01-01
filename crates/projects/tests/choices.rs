//! What workers run on: chosen by the leader, within what the user allows.

use crate::support::{Team, User, call, load, run, worker};
use huxflux_agents::{AllowedHarness, Choice, Choices, agent, set_choices, settings};
use huxflux_kernel::AgentId;
use huxflux_policy::Attempted;
use huxflux_projects::{NewProject, ProjectChange, ProposalAnswer, answer_proposal, change_project, project};
use huxflux_protocol::{
    AGENT_SETTINGS, AgentSettings, HARNESSES, KnownHarness, KnownHarnesses, Outcome, StartTurn,
};
use serde_json::{Value, json};

fn choice(harness: &str, model: Option<&str>) -> Choice {
    Choice { account: None, harness: harness.into(), model: model.map(ToOwned::to_owned), effort: None }
}

fn allowed(harness: &str, models: Option<&[&str]>) -> AllowedHarness {
    let models = models.map(|all| all.iter().map(|&one| one.to_owned()).collect());
    AllowedHarness { accounts: None, harness: harness.into(), models }
}

/// The machine has claude and codex, but not pi. What codex offers is not known.
async fn team(choices: Choices) -> Team {
    let mut team = Team::with(|new| NewProject { choices, workers: Some(5), ..new }).await;
    let known = |name: &str, installed| KnownHarness {
        name: name.into(),
        title: name.into(),
        installed,
        install: None,
        sign_in: None,
        accounts: false,
    };
    let harnesses = vec![known("claude", true), known("codex", true), known("pi", false)];
    team.runner.say(HARNESSES, &KnownHarnesses { harnesses }).await;
    let settings = json!([
        { "id": "m", "category": "model", "currentValue": "small",
          "options": [{ "value": "small" }, { "value": "large" }] },
        { "id": "e", "category": "thought_level", "currentValue": "low",
          "options": [{ "value": "low" }, { "value": "high" }] },
        { "id": "how", "category": "mode", "currentValue": "ask", "options": [{ "value": "auto" }] },
    ]);
    let offered = AgentSettings { agent: team.leader, harness: "claude".into(), settings };
    team.runner.say(AGENT_SETTINGS, &offered).await;
    team
}

/// Its harness, what was chosen for it, and why.
async fn started(team: &mut Team, arguments: Value) -> (AgentId, StartTurn, Option<String>) {
    let answer = team.call("start_worker", arguments).await;
    let id: AgentId = answer.trim_start_matches("Started ").trim_end_matches('.').parse().expect(&answer);
    team.prepare().await;
    let start = team.start(id).await;
    let because = team.hub.read(move |connection| agent(connection, id)).await.chosen_because;
    (id, start, because)
}

#[tokio::test]
async fn a_leader_chooses_by_the_work_and_says_why() {
    let mut team = team(Choices::default()).await;
    team.planned("1").await;
    let arguments = json!({ "task": 1, "model": "large", "effort": "high", "reason": "Hard to get right" });
    let (id, start, because) = started(&mut team, arguments).await;
    assert_eq!(start.harness, "claude");
    assert_eq!(json!(start.settings), json!({ "model": "large", "thought_level": "high" }));
    assert_eq!(because.as_deref(), Some("Hard to get right"));
    let text = team.call("get_project", json!({})).await;
    assert!(text.contains("(claude large high): working on #1"), "{text}");

    let arguments = json!({ "message": "Look around", "harness": "codex", "reason": "Backend" });
    assert_eq!(started(&mut team, arguments).await.1.harness, "codex");

    team.end(&start, Outcome::Finished).await;
    team.hear(team.leader).await;
    let arguments = json!({ "worker": id, "message": "Again", "harness": "codex", "reason": "Stuck" });
    assert_eq!(team.call("message_worker", arguments).await, "Sent.");
    let again = team.start(id).await;
    assert_eq!((again.harness.as_str(), json!(again.settings)), ("codex", json!({})));
}

#[tokio::test]
async fn what_nobody_chooses_comes_from_the_project_and_then_from_the_user() {
    let mut team = team(Choices::default()).await;
    let hello = || json!({ "message": "Hi" });
    let (_, start, because) = started(&mut team, hello()).await;
    assert_eq!((start.harness.as_str(), json!(start.settings)), ("claude", json!({})), "as its leader");
    assert_eq!(because, None);

    let general = Choices { default: Some(choice("claude", Some("small"))), ..Choices::default() };
    run(&team.hub, move |tx| set_choices(tx, User, None, general)).await.unwrap();
    let (_, start, _) = started(&mut team, hello()).await;
    assert_eq!(json!(start.settings), json!({ "model": "small" }));

    let own = Choices { default: Some(choice("codex", Some("any"))), ..Choices::default() };
    let (id, change) = (team.id, ProjectChange { choices: Some(own), ..ProjectChange::default() });
    run(&team.hub, move |tx| change_project(tx, User, id, &change)).await.unwrap();
    let (_, start, _) = started(&mut team, hello()).await;
    assert_eq!((start.harness.as_str(), json!(start.settings)), ("codex", json!({ "model": "any" })));

    team.planned("1").await;
    let caller = crate::support::caller(&team.hub, team.leader).await;
    let assign = move |tx: &mut huxflux_store::Tx<'_>| {
        let tool = huxflux_tasks::tools(huxflux_projects::may_start)
            .into_iter()
            .find(|tool| tool.definition().name == "save_task");
        tool.unwrap().call(tx, caller, json!({ "task": 1, "assign": "new" }))
    };
    assert!(matches!(run(&team.hub, assign).await, Ok(Attempted::Done(_))));
    team.prepare().await;
    let (_, start) = team.runner.expect::<StartTurn>(huxflux_protocol::START_TURN).await;
    assert_eq!(start.harness, "codex", "the other way to start a worker");
}

#[tokio::test]
async fn what_the_user_does_not_allow_is_refused_and_never_replaced() {
    let choices = Choices {
        allowed: Some(vec![allowed("claude", Some(&["small"])), allowed("pi", None)]),
        note: Some("Small ones, please".into()),
        default: None,
    };
    let team = team(choices).await;
    let start = async |more: Value| {
        let mut arguments = json!({ "message": "Hi", "reason": "x" });
        arguments.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        team.call("start_worker", arguments).await
    };
    assert_eq!(start(json!({ "harness": "codex" })).await, "harness_not_allowed");
    assert_eq!(start(json!({ "harness": "pi" })).await, "harness_missing");
    assert_eq!(start(json!({ "model": "large" })).await, "model_not_allowed");
    assert_eq!(start(json!({})).await, "model_not_allowed", "its harness could take any");
    assert_eq!(start(json!({ "model": "small", "mode": "auto" })).await, "invalid_arguments");
    assert_eq!(start(json!({ "model": "small", "reason": " " })).await, "reason_missing");
    let id = team.id;
    assert_eq!(team.hub.read(move |connection| project(connection, id)).await.agents, [team.leader]);

    let (caller, leader) = (crate::support::caller(&team.hub, team.leader).await, team.leader);
    let refused = move |tx: &mut huxflux_store::Tx<'_>| {
        let tool =
            huxflux_projects::tools().into_iter().find(|tool| tool.definition().name == "start_worker");
        let arguments = json!({ "message": "Hi", "harness": "codex", "reason": "x" });
        tool.unwrap().call(tx, caller, arguments).map(drop)
    };
    let error = team.hub.write(refused).await.unwrap_err();
    assert_eq!(
        error.to_string().split_once("You can choose:").unwrap().1.trim(),
        "claude: models small; effort low, high",
        "{leader} sees what is possible"
    );
    let text = team.call("get_project", json!({ "choices": true })).await;
    assert!(
        text.ends_with(
            "Workers can run on:\nclaude: models small; effort low, high\n\n\
             The user about harnesses and models: Small ones, please"
        ),
        "{text}"
    );
    assert!(!team.call("get_project", json!({})).await.contains("Small ones"), "only when it is needed");
}

#[tokio::test]
async fn a_harness_at_its_usage_limit_is_not_started_again() {
    let mut team = team(Choices::default()).await;
    let (_, start, _) = started(&mut team, json!({ "message": "Hi" })).await;
    let used_up = |resets_at_ms| Outcome::UsageLimit { message: "Used up".into(), resets_at_ms };
    team.end(&start, used_up(Some(4_102_444_800_000))).await;
    assert_eq!(team.call("start_worker", json!({ "message": "Hi" })).await, "usage_limit");
    let text = team.call("get_project", json!({ "choices": true })).await;
    assert!(
        text.contains("claude: models small, large; effort low, high; usage limit reached until 2100-01-01T"),
        "{text}"
    );
    assert!(text.contains("\ncodex: models are not known yet"), "{text}");
    let other = json!({ "message": "Hi", "harness": "codex", "reason": "The other is used up" });
    let (_, start, _) = started(&mut team, other).await;
    team.end(&start, used_up(Some(1))).await;
    let again = json!({ "message": "Hi", "harness": "codex", "reason": "It is over" });
    started(&mut team, again).await;
}

#[tokio::test]
async fn a_proposal_shows_what_workers_are_meant_to_run_on() {
    let team = team(Choices::default()).await;
    let helper = worker(&team.hub, team.machine, None).await;
    let propose = async |uses: Value| {
        let arguments = json!({ "name": "Docs", "goal": "All", "workers": 1, "tokens": 5, "uses": uses });
        call(&team.hub, helper, "start_project", arguments).await
    };
    assert_eq!(propose(json!([{ "harness": "pi", "reason": "x" }])).await, "harness_missing");
    assert_eq!(propose(json!([{ "harness": "claude", "reason": "" }])).await, "reason_missing");
    let uses = json!([{ "harness": "claude", "model": "small", "reason": "Docs are easy" }]);
    assert!(propose(uses).await.starts_with("Proposed."));
    let all = team.hub.read(huxflux_projects::projects).await;
    let proposed = all.iter().find(|project| project.leader == helper).unwrap();
    let uses = &proposed.proposal.as_ref().unwrap().uses;
    assert_eq!(
        (&uses[0].choice, uses[0].reason.as_str()),
        (&choice("claude", Some("small")), "Docs are easy")
    );

    let id = proposed.id;
    let limits = Choices { allowed: Some(vec![allowed("codex", None)]), ..Choices::default() };
    let change = ProjectChange { choices: Some(limits.clone()), ..ProjectChange::default() };
    run(&team.hub, move |tx| answer_proposal(tx, User, id, ProposalAnswer::Approve(change.into())))
        .await
        .unwrap();
    assert_eq!(load(&team.hub, id).await.choices, limits);
    let small = json!({ "message": "Hi" });
    assert_eq!(call(&team.hub, helper, "start_worker", small).await, "harness_not_allowed");
    let chosen = team.hub.read(move |connection| settings(connection, helper)).await.chosen;
    assert_eq!(json!(chosen), json!({}), "the leader itself stays as it is");
}
