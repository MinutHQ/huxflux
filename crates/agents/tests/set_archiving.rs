use huxflux_agents::{
    Archiving, ArchivingChange, archive_agent, archiving, change_archiving, pin_agent, restore_agent,
    set_archiving, work_goes_on, work_merged,
};
use huxflux_kernel::AgentId;
use huxflux_policy::Caller::{self, User};
use huxflux_protocol::{Failure, Outcome, STOP_PROGRAMS, STOP_TURN, StopPrograms, StopTurn};
use huxflux_testkit::Hub;

use crate::support::{
    as_agent, bot_chat, create, end, hub, lead, load, ready_agent, say, start, working_agent,
};

const BOTH: Archiving = Archiving { archive_merged: true, stop_programs: true };
const MERGED: Archiving = Archiving { archive_merged: true, stop_programs: false };

async fn set(hub: &Hub, settings: Archiving) {
    hub.write(move |tx| set_archiving(tx, User, settings)).await.unwrap();
}

async fn merged(hub: &Hub, agent: AgentId) {
    hub.write(move |tx| work_merged(tx, agent)).await.unwrap();
}

async fn is_archived(hub: &Hub, agent: AgentId) -> bool {
    load(hub, agent).await.archived_at_ms.is_some()
}

#[tokio::test]
async fn everything_is_off_until_the_user_turns_it_on() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    assert_eq!(hub.read(archiving).await, Archiving::default());
    merged(&hub, agent).await;
    assert!(!is_archived(&hub, agent).await);
    hub.write(move |tx| archive_agent(tx, User, agent)).await.unwrap();
    assert!(runner.pending().await.is_empty(), "nothing is stopped");

    let refused = hub.write(move |tx| set_archiving(tx, as_agent(agent), BOTH)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    for _ in 0..2 {
        set(&hub, BOTH).await;
    }
    assert_eq!(hub.read(archiving).await, BOTH);
    assert_eq!(hub.events_about("archiving").await, ["archiving.changed"]);
}

#[tokio::test]
async fn each_part_can_change_alone() {
    let hub = hub();
    let change = async |archive_merged, stop_programs| {
        let change = ArchivingChange { archive_merged, stop_programs };
        hub.write(move |tx| change_archiving(tx, User, change)).await.unwrap();
        hub.read(archiving).await
    };
    assert_eq!(change(Some(true), None).await, MERGED);
    assert_eq!(change(None, Some(true)).await, BOTH);
    assert_eq!(change(None, None).await, BOTH);
    assert_eq!(change(None, Some(false)).await, MERGED);

    let (agent, _runner) = ready_agent(&hub).await;
    let refused =
        hub.write(move |tx| change_archiving(tx, as_agent(agent), ArchivingChange::default())).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
}

#[tokio::test]
async fn its_programs_are_stopped_after_its_turn() {
    let hub = hub();
    set(&hub, BOTH).await;
    let (agent, mut runner, turn) = working_agent(&hub).await;
    hub.write(move |tx| archive_agent(tx, User, agent)).await.unwrap();
    assert_eq!(runner.expect::<StopTurn>(STOP_TURN).await.1.turn, turn);
    let workspace = load(&hub, agent).await.workspace;
    assert_eq!(runner.expect::<StopPrograms>(STOP_PROGRAMS).await.1, StopPrograms { workspace, agent });
    hub.write(move |tx| archive_agent(tx, User, agent)).await.unwrap();
    assert!(runner.pending().await.is_empty(), "only once");
}

#[tokio::test]
async fn a_chat_that_was_never_set_up_has_nothing_to_stop() {
    let hub = hub();
    set(&hub, BOTH).await;
    let machine = hub.pair().await;
    let agent = create(&hub, User, machine).await;
    hub.write(move |tx| archive_agent(tx, User, agent)).await.unwrap();
    let mut runner = hub.connect(machine).await;
    assert!(runner.pending().await.iter().all(|command| command.kind != STOP_PROGRAMS));
}

#[tokio::test]
async fn an_idle_chat_is_archived_at_once_and_can_come_back() {
    let hub = hub();
    set(&hub, MERGED).await;
    let (agent, mut runner) = ready_agent(&hub).await;
    merged(&hub, agent).await;
    assert!(is_archived(&hub, agent).await);
    hub.write(move |tx| restore_agent(tx, User, agent)).await.unwrap();
    say(&hub, agent, "more").await;
    let turn = start(&mut runner, "more").await;
    end(&mut runner, turn, Outcome::Finished).await;
    assert!(!is_archived(&hub, agent).await, "only the merge did it");
}

#[tokio::test]
async fn a_working_chat_ends_its_turn_first() {
    let hub = hub();
    set(&hub, MERGED).await;
    let (agent, mut runner, turn) = working_agent(&hub).await;
    merged(&hub, agent).await;
    assert!(!is_archived(&hub, agent).await);
    assert!(runner.pending().await.is_empty(), "nothing is stopped");
    end(&mut runner, turn, Outcome::Finished).await;
    assert!(is_archived(&hub, agent).await);
}

#[tokio::test]
async fn it_stays_if_the_turn_did_not_finish_or_something_else_came_up() {
    let failure = Failure { code: "broken".into(), message: "It broke.".into() };
    for outcome in [Outcome::Stopped, Outcome::Failed(failure)] {
        let hub = hub();
        set(&hub, MERGED).await;
        let (agent, mut runner, turn) = working_agent(&hub).await;
        merged(&hub, agent).await;
        end(&mut runner, turn, outcome).await;
        assert!(!is_archived(&hub, agent).await);
    }

    let hub = hub();
    set(&hub, MERGED).await;
    let (agent, mut runner, turn) = working_agent(&hub).await;
    say(&hub, agent, "second").await;
    merged(&hub, agent).await;
    end(&mut runner, turn, Outcome::Finished).await;
    let turn = start(&mut runner, "second").await;
    end(&mut runner, turn, Outcome::Finished).await;
    assert!(!is_archived(&hub, agent).await, "the user went on with something else");

    say(&hub, agent, "third").await;
    let turn = start(&mut runner, "third").await;
    merged(&hub, agent).await;
    hub.write(move |tx| work_goes_on(tx, agent)).await.unwrap();
    end(&mut runner, turn, Outcome::Finished).await;
    assert!(!is_archived(&hub, agent).await, "it has another open pull request");
}

#[tokio::test]
async fn pinned_chats_and_those_that_others_started_stay() {
    let hub = hub();
    set(&hub, MERGED).await;
    let (agent, _runner) = ready_agent(&hub).await;
    hub.write(move |tx| pin_agent(tx, User, agent, true)).await.unwrap();
    merged(&hub, agent).await;
    assert!(!is_archived(&hub, agent).await);

    let leader: Caller = lead(&hub, agent).await;
    let machine = load(&hub, agent).await.machine;
    let worker = create(&hub, leader, machine).await;
    merged(&hub, worker).await;
    assert!(!is_archived(&hub, worker).await, "its leader may go on with it");

    let (of_bot, _runner, _) = bot_chat(&hub).await;
    merged(&hub, of_bot).await;
    assert!(!is_archived(&hub, of_bot).await);
}
