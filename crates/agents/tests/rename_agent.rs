//! Names say what is being done, change at fixed moments, and never against the user.

use crate::support::{as_agent, create, end, hub, lead, load, new_agent, next_start, prepare, say, start};
use huxflux_agents::{
    NameSource, NamedBy, Naming, NewAgent, NewMessage, create_agent, rename_agent, set_naming, tell_agent,
};
use huxflux_kernel::{AgentId, CommandId, EntryId, TurnId};
use huxflux_policy::{Attempted, Caller};
use huxflux_protocol::{
    AGENT_TITLE, ASK, AgentTitle, Answered, Ask, Outcome, PREPARE_WORKSPACE, PrepareWorkspace, RENAME_LINE,
    RenameLine, TURN_ENTRY, TurnEntry,
};
use huxflux_testkit::{Hub, Runner};
use huxflux_workspaces::{add_repository, workspace};

const TICKET: &str = "https://tracker.example/issue/ABC-123";

async fn begin(hub: &Hub, text: &str) -> (AgentId, Runner) {
    let machine = hub.pair().await;
    let message = NewMessage { text: text.into(), ..NewMessage::default() };
    let new = NewAgent { name: None, message: Some(message), ..new_agent(machine, "") };
    let created = hub.write(move |tx| create_agent(tx, Caller::User, new)).await.unwrap();
    let Attempted::Done(id) = created else { panic!("{created:?}") };
    (id, hub.connect(machine).await)
}

async fn asked(runner: &mut Runner) -> (CommandId, Ask) {
    runner.expect(ASK).await
}

async fn suggest(runner: &mut Runner, text: &str) {
    let (command, _) = asked(runner).await;
    answer(runner, command, text).await;
}

async fn answer(runner: &mut Runner, command: CommandId, text: &str) {
    runner.done(command, &Answered { text: text.into(), tokens: Some(700) }).await;
}

async fn finish(runner: &mut Runner, turn: TurnId, reply: &str) {
    let content = serde_json::json!({ "text": reply });
    let entry = TurnEntry { turn, id: EntryId::generate(), kind: "text".into(), content };
    runner.say(TURN_ENTRY, &entry).await;
    end(runner, turn, Outcome::Finished).await;
}

async fn name(hub: &Hub, id: AgentId) -> (String, NameSource) {
    let agent = load(hub, id).await;
    (agent.name, agent.name_source)
}

fn is(name: &str, source: NameSource) -> (String, NameSource) {
    (name.into(), source)
}

async fn rename(hub: &Hub, id: AgentId, name: Option<&'static str>) {
    hub.write(move |tx| rename_agent(tx, Caller::User, id, name)).await.unwrap();
}

async fn choose(hub: &Hub, naming: Naming) {
    hub.write(move |tx| set_naming(tx, Caller::User, naming)).await.unwrap();
}

#[tokio::test]
async fn it_has_a_name_at_once_and_a_better_one_as_the_work_becomes_clear() {
    let hub = hub();
    let (id, mut runner) = begin(&hub, "The login page is broken").await;
    assert_eq!(name(&hub, id).await, is("The login page is broken", NameSource::Message));
    prepare(&mut runner).await;
    let (command, first) = asked(&mut runner).await;
    assert_eq!((first.harness.as_str(), first.model), ("claude", None));
    assert!(first.text.contains("The login page is broken") && !first.text.contains("<reply>"));
    answer(&mut runner, command, "Fix login page").await;
    assert_eq!(name(&hub, id).await, is("Fix login page", NameSource::Model));

    let turn = start(&mut runner, "The login page is broken").await;
    finish(&mut runner, turn, "The redirect was wrong.").await;
    let (command, second) = asked(&mut runner).await;
    assert!(second.text.contains("now: Fix login page") && second.text.contains("The redirect was wrong."));
    answer(&mut runner, command, "keep").await;
    assert_eq!(name(&hub, id).await.0, "Fix login page");

    say(&hub, id, "Now add dark mode").await;
    let turn = start(&mut runner, "Now add dark mode").await;
    finish(&mut runner, turn, "Done.").await;
    suggest(&mut runner, "Add dark mode").await;
    let agent = load(&hub, id).await;
    assert_eq!(agent.name, "Add dark mode");
    assert_eq!((agent.naming.requests, agent.naming.tokens), (3, 2100));
    let events = hub.events_about(&format!("agent:{id}")).await;
    assert_eq!(events.iter().filter(|kind| *kind == "agent.renamed").count(), 2);
}

#[tokio::test]
async fn a_ticket_is_named_after_its_work_once_the_agent_has_read_it() {
    let hub = hub();
    let (id, mut runner) = begin(&hub, &format!("Work on {TICKET}")).await;
    assert_eq!(name(&hub, id).await, is("Ticket ABC-123", NameSource::Ticket));
    prepare(&mut runner).await;
    // Nothing is asked before that, because the answer could only be a guess.
    let turn = start(&mut runner, &format!("Work on {TICKET}")).await;
    finish(&mut runner, turn, "I made exports faster.").await;
    suggest(&mut runner, "Speed up exports").await;
    assert_eq!(name(&hub, id).await, is("Speed up exports", NameSource::Model));
}

#[tokio::test]
async fn the_users_name_wins_until_they_give_it_back() {
    let hub = hub();
    let (id, mut runner) = begin(&hub, "The login page is broken").await;
    prepare(&mut runner).await;
    let (late, _) = asked(&mut runner).await;
    rename(&hub, id, Some(" Mine ")).await;
    answer(&mut runner, late, "Fix login page").await;
    runner.say(AGENT_TITLE, &AgentTitle { agent: id, title: "Title".into() }).await;
    let turn = start(&mut runner, "The login page is broken").await;
    finish(&mut runner, turn, "Fixed.").await;
    assert_eq!(name(&hub, id).await, is("Mine", NameSource::User));
    assert_eq!(runner.pending().await, [], "nothing is asked for a name that stays");
    assert_eq!(load(&hub, id).await.naming.tokens, 700, "what was used is shown all the same");

    rename(&hub, id, None).await;
    assert_eq!(name(&hub, id).await, is("The login page is broken", NameSource::Message));
    let (command, again) = asked(&mut runner).await;
    assert!(again.text.contains("Fixed."));
    answer(&mut runner, command, "Fix login page").await;
    assert_eq!(name(&hub, id).await, is("Fix login page", NameSource::Model));
}

#[tokio::test]
async fn only_the_user_names_agents_and_chooses_how() {
    let hub = hub();
    let machine = hub.pair().await;
    let id = create(&hub, Caller::User, machine).await;
    let refused = hub.write(move |tx| rename_agent(tx, as_agent(id), id, Some("x"))).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    let refused = hub.write(move |tx| set_naming(tx, as_agent(id), Naming::default())).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    let refused = hub.write(move |tx| rename_agent(tx, Caller::User, id, Some(" "))).await;
    assert_eq!(refused.unwrap_err().code(), "invalid_name");
    assert_eq!(name(&hub, id).await, is("worker", NameSource::User));
    let named = create(&hub, lead(&hub, id).await, machine).await;
    assert_eq!(name(&hub, named).await, is("worker", NameSource::Task));
    let nameless = NewAgent { name: None, ..new_agent(machine, "") };
    let refused = hub.write(move |tx| create_agent(tx, Caller::User, nameless)).await;
    assert_eq!(refused.unwrap_err().code(), "no_name");
}

#[tokio::test]
async fn news_from_the_hub_never_gives_a_name() {
    let hub = hub();
    let machine = hub.pair().await;
    let first = create(&hub, Caller::User, machine).await;
    let id = create(&hub, lead(&hub, first).await, machine).await;
    let news =
        move |tx: &mut huxflux_store::Tx<'_>| tell_agent(tx, id, "pull:1".into(), "A check failed".into());
    assert!(hub.write(news).await.unwrap().is_some());
    let mut runner = hub.connect(machine).await;
    prepare(&mut runner).await;
    prepare(&mut runner).await;
    let turn = start(&mut runner, "A check failed").await;
    finish(&mut runner, turn, "Fixed the check.").await;
    assert_eq!(runner.pending().await, []);
    say(&hub, id, "Add dark mode").await;
    asked(&mut runner).await;
}

#[tokio::test]
async fn an_answer_that_is_too_late_is_not_used() {
    let hub = hub();
    let (id, mut runner) = begin(&hub, "The login page is broken").await;
    prepare(&mut runner).await;
    let (late, _) = asked(&mut runner).await;
    let turn = start(&mut runner, "The login page is broken").await;
    finish(&mut runner, turn, "Fixed.").await;
    suggest(&mut runner, "Fix login page").await;
    answer(&mut runner, late, "Look at login").await;
    assert_eq!(name(&hub, id).await.0, "Fix login page");
}

#[tokio::test]
async fn a_failure_keeps_the_name_and_says_why() {
    let hub = hub();
    let (id, mut runner) = begin(&hub, "The login page is broken").await;
    prepare(&mut runner).await;
    let (command, _) = asked(&mut runner).await;
    runner.fail(command, "no_small_model").await;
    let agent = load(&hub, id).await;
    assert_eq!(agent.name, "The login page is broken");
    assert_eq!(agent.naming.failure.unwrap().code, "no_small_model");
    let turn = start(&mut runner, "The login page is broken").await;
    finish(&mut runner, turn, "Fixed.").await;
    suggest(&mut runner, "I'm sorry, but https://example.com is all I know").await;
    let agent = load(&hub, id).await;
    assert_eq!(agent.name, "The login page is broken");
    assert_eq!(agent.naming.failure.unwrap().code, "no_name");
}

#[tokio::test]
async fn the_user_chooses_who_names() {
    let hub = hub();
    let other = Naming { harness: Some("codex".into()), model: Some("tiny".into()), ..Naming::default() };
    choose(&hub, Naming { max_tokens: 700, ..other }).await;
    let (id, mut runner) = begin(&hub, "The login page is broken").await;
    prepare(&mut runner).await;
    let (command, ask) = asked(&mut runner).await;
    assert_eq!((ask.harness.as_str(), ask.model.as_deref()), ("codex", Some("tiny")));
    answer(&mut runner, command, "keep").await;
    let turn = start(&mut runner, "The login page is broken").await;
    finish(&mut runner, turn, "Fixed.").await;
    assert_eq!(runner.pending().await, [], "the limit is reached");
    assert_eq!(name(&hub, id).await.1, NameSource::Message);
}

#[tokio::test]
async fn the_harness_can_name_and_a_title_with_only_a_link_is_none() {
    let hub = hub();
    let (id, mut runner) = begin(&hub, "The login page is broken").await;
    prepare(&mut runner).await;
    asked(&mut runner).await;
    let title = |title: &str| AgentTitle { agent: id, title: title.into() };
    runner.say(AGENT_TITLE, &title("Early")).await;
    assert_eq!(name(&hub, id).await.1, NameSource::Message, "a model names it");

    choose(&hub, Naming { by: NamedBy::Harness, ..Naming::default() }).await;
    let turn = start(&mut runner, "The login page is broken").await;
    finish(&mut runner, turn, "Fixed.").await;
    runner.say(AGENT_TITLE, &title(TICKET)).await;
    assert_eq!(name(&hub, id).await.1, NameSource::Message);
    // Also after the turn has ended.
    runner.say(AGENT_TITLE, &title("Fix login page")).await;
    assert_eq!(name(&hub, id).await, is("Fix login page", NameSource::Harness));
    assert_eq!(runner.pending().await, []);

    let mut other = hub.connect(hub.pair().await).await;
    other.say(AGENT_TITLE, &title("Evil")).await;
    choose(&hub, Naming { by: NamedBy::Off, ..Naming::default() }).await;
    runner.say(AGENT_TITLE, &title("Other")).await;
    assert_eq!(name(&hub, id).await.0, "Fix login page");
}

#[tokio::test]
async fn a_branch_is_named_after_the_first_good_name() {
    let hub = hub();
    choose(&hub, Naming { line_prefix: "me".into(), ..Naming::default() }).await;
    let machine = hub.pair().await;
    let url = Some("https://example.com/app.git");
    let repository = hub.write(move |tx| add_repository(tx, Caller::User, "app", url)).await.unwrap();
    let message = NewMessage { text: "The login page is broken".into(), ..NewMessage::default() };
    let new = NewAgent {
        name: None,
        message: Some(message),
        repository: Some(repository),
        ..new_agent(machine, "")
    };
    let created = hub.write(move |tx| create_agent(tx, Caller::User, new)).await.unwrap();
    let Attempted::Done(id) = created else { panic!("{created:?}") };
    let mut runner = hub.connect(machine).await;
    let (command, sent) = runner.expect::<PrepareWorkspace>(PREPARE_WORKSPACE).await;
    assert_eq!(sent.line.as_deref(), Some("me/the-login-page-is-broken"));
    // The name arrives before there is a branch to rename.
    suggest(&mut runner, "Fix login page").await;
    runner.done(command, &huxflux_protocol::WorkspacePrepared { folder: "/w/1".into() }).await;
    let (_, renamed) = runner.expect::<RenameLine>(RENAME_LINE).await;
    assert_eq!(renamed.line, "me/fix-login-page");
    next_start(&mut runner).await;
    rename(&hub, id, Some("Something else")).await;
    assert_eq!(runner.pending().await, [], "it is renamed once only");
    let place = load(&hub, id).await.workspace;
    let folder = hub.read(move |connection| workspace(connection, place)).await.unwrap().folder;
    assert_eq!(folder.as_deref(), Some("/w/1"));
}
