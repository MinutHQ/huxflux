//! Agents that use different logins of the same harness.

use std::collections::BTreeMap;

use huxflux_agents::{
    AllowedHarness, Choices, NewAgent, Wanted, accounts_at_limit, change_harness, choice_for,
    choose_for_worker, create_agent, offers, set_choices, switch_cost,
};
use huxflux_kernel::{Account, AgentId, ProjectId};
use huxflux_machines::{AccountPlace, add_account, remove_account, rename_account, set_default_account};
use huxflux_policy::{Attempted, Caller, Subject};
use huxflux_protocol::{
    HARNESSES, KnownHarness, KnownHarnesses, Outcome, StartTurn, TURN_CONTEXT, TurnContext, TurnStarted,
};
use huxflux_testkit::{Hub, Runner};
use huxflux_tools::{Role, set_role};

use crate::support::{a_bot, bot_rights, create, end, hub, load, new_agent, next_start, prepare, say};

struct World {
    hub: Hub,
    runner: Runner,
    machine: huxflux_kernel::MachineId,
    work: Account,
    other: Account,
}

/// A machine whose harness has the accounts Main, Work and Other.
async fn world() -> World {
    let hub = hub();
    let off =
        huxflux_agents::Naming { by: huxflux_agents::NamedBy::Off, ..huxflux_agents::Naming::default() };
    hub.write(move |tx| huxflux_agents::set_naming(tx, Caller::User, off)).await.unwrap();
    let machine = hub.pair().await;
    let mut runner = hub.connect(machine).await;
    let known = |name: &str| KnownHarness {
        name: name.into(),
        title: name.into(),
        installed: true,
        install: None,
        sign_in: None,
        accounts: true,
    };
    runner.say(HARNESSES, &KnownHarnesses { harnesses: vec![known("claude"), known("codex")] }).await;
    let add = async |name| {
        let added = hub.write(move |tx| add_account(tx, Caller::User, machine, "claude", name)).await;
        Account::Added(added.unwrap())
    };
    let (work, other) = (add("Work").await, add("Other").await);
    World { hub, runner, machine, work, other }
}

impl World {
    async fn start(&self, caller: Caller, new: NewAgent) -> Result<AgentId, &'static str> {
        match self.hub.write(move |tx| create_agent(tx, caller, new)).await {
            Ok(Attempted::Done(id)) => Ok(id),
            Ok(Attempted::NotAllowed(decision)) => panic!("{decision:?}"),
            Err(error) => Err(error.code()),
        }
    }

    async fn account(&self, id: AgentId) -> Account {
        load(&self.hub, id).await.account
    }

    async fn switch(&self, id: AgentId, account: Account) -> Result<(), &'static str> {
        let change = self.hub.write(move |tx| {
            change_harness(tx, Caller::User, id, ("claude", Some(account)), BTreeMap::new())
        });
        change.await.map_err(|error| error.code())
    }

    async fn set_default(&self, place: AccountPlace, account: Account) {
        let machine = self.machine;
        self.hub
            .write(move |tx| set_default_account(tx, Caller::User, (machine, "claude"), place, Some(account)))
            .await
            .unwrap();
    }

    /// Sends a message and confirms the turn. The session is named after the account.
    async fn turn(&mut self, id: AgentId, text: &str) -> StartTurn {
        say(&self.hub, id, text).await;
        let (command, start) = next_start(&mut self.runner).await;
        let session = Some(format!("session of {}", start.account));
        self.runner.done(command, &TurnStarted { session }).await;
        start
    }

    /// A leader that uses this account.
    async fn leader(&mut self, account: Account) -> (AgentId, Caller, ProjectId) {
        let new = NewAgent { account: Some(account), ..new_agent(self.machine, "leader") };
        let leader = self.start(Caller::User, new).await.unwrap();
        prepare(&mut self.runner).await;
        let project = ProjectId::generate();
        self.hub.write(move |tx| set_role(tx, leader, Role::Leader, Some(project))).await.unwrap();
        (leader, Caller::Agent(Subject { agent: leader, project: Some(project) }), project)
    }

    async fn allow(&self, project: ProjectId, accounts: Vec<Account>) {
        let allowed = AllowedHarness { harness: "claude".into(), accounts: Some(accounts), models: None };
        let choices = Choices { allowed: Some(vec![allowed]), ..Choices::default() };
        self.hub.write(move |tx| set_choices(tx, Caller::User, Some(project), choices)).await.unwrap();
    }

    async fn limit(&mut self, id: AgentId, resets_at_ms: Option<i64>) {
        let start = self.turn(id, "go").await;
        let outcome = Outcome::UsageLimit { message: "Used up".into(), resets_at_ms };
        end(&mut self.runner, start.turn, outcome).await;
    }
}

fn named(account: &str) -> Wanted {
    Wanted { account: Some(account.into()), ..Wanted::default() }
}

#[tokio::test]
async fn a_new_agent_gets_the_closest_default_unless_the_user_names_one() {
    let world = world().await;
    let project = ProjectId::generate();
    let new = || new_agent(world.machine, "a");
    let in_project = || NewAgent { project: Some(project), ..new() };
    let start = async |new| world.account(world.start(Caller::User, new).await.unwrap()).await;
    assert_eq!(start(new()).await, Account::First);
    world.set_default(AccountPlace::default(), world.work).await;
    world.set_default(AccountPlace { project: Some(project), repository: None }, world.other).await;
    assert_eq!((start(new()).await, start(in_project()).await), (world.work, world.other));
    assert_eq!(start(NewAgent { account: Some(Account::First), ..in_project() }).await, Account::First);

    let codex = NewAgent { harness: "codex".into(), account: Some(world.work), ..new() };
    assert_eq!(world.start(Caller::User, codex).await, Err("account_not_found"), "of another harness");
}

#[tokio::test]
async fn another_account_counts_from_the_next_message_and_gets_the_whole_conversation() {
    let mut world = world().await;
    let agent = create(&world.hub, Caller::User, world.machine).await;
    prepare(&mut world.runner).await;
    let first = world.turn(agent, "first").await;
    assert_eq!((first.account, first.session.as_deref(), first.handover), (Account::First, None, false));
    world.switch(agent, world.work).await.unwrap();
    assert_eq!(world.runner.pending().await, [], "the turn goes on as it is");
    let used = TurnContext { turn: first.turn, tokens: 30_000, size: None };
    world.runner.say(TURN_CONTEXT, &used).await;
    end(&mut world.runner, first.turn, Outcome::Finished).await;

    let cost = world.hub.read(move |connection| switch_cost(connection, agent, None)).await;
    assert!(cost.tokens == Some(cost.handover_tokens) && cost.handover_tokens > 0, "{cost:?}");
    let second = world.turn(agent, "second").await;
    assert_eq!((second.account, second.session.as_deref(), second.handover), (world.work, None, true));
    end(&mut world.runner, second.turn, Outcome::Finished).await;

    world.switch(agent, Account::First).await.unwrap();
    let back = world.hub.read(move |connection| switch_cost(connection, agent, None)).await;
    assert_eq!(back.tokens, Some(30_000 + back.handover_tokens), "only what was said since is new");
    let third = world.turn(agent, "third").await;
    let own = Some("session of first");
    assert_eq!((third.account, third.session.as_deref(), third.handover), (Account::First, own, true));
}

#[tokio::test]
async fn an_account_that_was_removed_is_never_replaced_by_another() {
    let mut world = world().await;
    let new = NewAgent { account: Some(world.work), ..new_agent(world.machine, "a") };
    let agent = world.start(Caller::User, new).await.unwrap();
    prepare(&mut world.runner).await;
    let (machine, Account::Added(id)) = (world.machine, world.work) else { panic!() };
    world.hub.write(move |tx| remove_account(tx, Caller::User, machine, id)).await.unwrap();
    say(&world.hub, agent, "go").await;
    assert_eq!(world.runner.pending().await, []);
    let last = world.hub.read(huxflux_agents::last_turns).await.remove(0);
    assert_eq!(last.failure.unwrap().code, "account_removed");
    assert_eq!(world.switch(agent, world.work).await, Ok(()), "it has that one already");
    assert_eq!(world.switch(agent, world.other).await, Ok(()));
    assert_eq!(world.switch(agent, world.work).await, Err("account_removed"));
    assert_eq!(world.turn(agent, "go").await.account, world.other);
}

#[tokio::test]
async fn at_a_limit_only_that_account_is_held_up() {
    let mut world = world().await;
    let agent = create(&world.hub, Caller::User, world.machine).await;
    prepare(&mut world.runner).await;
    world.limit(agent, None).await;
    let machine = world.machine;
    let held = world.hub.read(move |connection| accounts_at_limit(connection, machine, 0)).await;
    assert_eq!(held.keys().map(|seat| seat.account).collect::<Vec<_>>(), [Account::First]);
    assert_eq!(load(&world.hub, agent).await.usage_limit.unwrap().account, Account::First);
    assert_eq!(world.runner.pending().await, [], "nobody switches but the user");

    world.switch(agent, world.work).await.unwrap();
    let (_, again) = next_start(&mut world.runner).await;
    assert_eq!((again.account, again.message.text.as_str()), (world.work, "go"));
}

#[tokio::test]
async fn workers_get_the_account_of_their_leader_and_no_other() {
    let mut world = world().await;
    let (leader, by_leader, project) = world.leader(world.work).await;
    // What the user chose for their own agents doesn't matter here.
    world.set_default(AccountPlace::default(), world.other).await;
    let new = || new_agent(world.machine, "worker");
    let worker = world.start(by_leader, new()).await.unwrap();
    assert_eq!(world.account(worker).await, world.work);
    for account in [Account::First, world.other] {
        let refused = world.start(by_leader, NewAgent { account: Some(account), ..new() }).await;
        assert_eq!(refused, Err("account_not_allowed"));
    }
    let choose = async |wanted: Wanted| {
        let choose = move |tx: &mut huxflux_store::Tx<'_>| {
            choose_for_worker(tx, by_leader, worker, wanted, "More is left there")
        };
        world.hub.write(choose).await
    };
    let refused = choose(named("Other")).await.unwrap_err();
    assert_eq!(refused.code(), "account_not_allowed");
    assert!(!refused.message().contains("Main"), "it doesn't learn what else there is: {refused}");

    world.allow(project, vec![world.work, world.other]).await;
    choose(named("other")).await.unwrap();
    assert_eq!(world.account(worker).await, world.other);
    let asked = world.hub.store.read(move |connection| choice_for(connection, leader, named("Other"))).await;
    assert_eq!(asked.unwrap().account, Some(world.other));
    let text = world.hub.write(move |tx| offers(tx, leader)).await.unwrap();
    assert!(text.contains("accounts Work, Other") && !text.contains("Main"), "{text}");
    assert!(!text.contains("acc_"), "{text}");
}

#[tokio::test]
async fn a_leader_sees_which_account_has_reached_its_limit() {
    let mut world = world().await;
    let (leader, by_leader, project) = world.leader(Account::First).await;
    world.allow(project, vec![Account::First, world.work]).await;
    let machine = world.machine;
    world
        .hub
        .write(move |tx| rename_account(tx, Caller::User, machine, ("claude", Account::First), "Private"))
        .await
        .unwrap();
    let blocked = create(&world.hub, Caller::User, machine).await;
    prepare(&mut world.runner).await;
    world.limit(blocked, None).await;
    let text = world.hub.write(move |tx| offers(tx, leader)).await.unwrap();
    assert!(text.contains("accounts Private (usage limit reached), Work"), "{text}");
    let new = || new_agent(machine, "worker");
    assert_eq!(world.start(by_leader, new()).await, Err("usage_limit"));
    let work = NewAgent { account: Some(world.work), ..new() };
    assert!(world.start(by_leader, work).await.is_ok());
}

#[tokio::test]
async fn an_outside_agent_gets_the_default_and_can_not_name_an_account() {
    let world = world().await;
    let bot = Caller::Outside(a_bot(&world.hub, "Helper", bot_rights(world.machine)).await);
    world.set_default(AccountPlace::default(), world.work).await;
    let new = || new_agent(world.machine, "worker");
    let worker = world.start(bot, new()).await.unwrap();
    assert_eq!(world.account(worker).await, world.work);
    for account in [Account::First, world.other] {
        let named = NewAgent { account: Some(account), ..new() };
        assert_eq!(world.start(bot, named).await, Err("user_only"));
    }
}
