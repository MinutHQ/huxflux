use crate::support::{as_agent, end, hub, open, reading, ready_agent, seen, talk, working_agent};
use huxflux_agents::{Reading, mark_read, mark_unread};
use huxflux_kernel::{AgentId, ProjectId};
use huxflux_policy::Caller::User;
use huxflux_protocol::Outcome;
use huxflux_testkit::Hub;
use huxflux_tools::{Role, set_role};

async fn mark(hub: &Hub, id: AgentId) {
    hub.write(move |tx| mark_unread(tx, User, id)).await.unwrap();
}

#[tokio::test]
async fn a_marked_chat_is_unread_until_it_is_opened_again() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    talk(&hub, &mut runner, agent, "one").await;
    let before = seen(&hub).await;
    open(&hub, agent).await;
    let read = reading(&hub, agent).await;
    mark(&hub, agent).await;
    let marked = Reading { unread: true, marked_unread: true, ..read };
    assert_eq!(reading(&hub, agent).await, marked, "how far it was read stays");
    mark(&hub, agent).await;
    let events = hub.events_about(&format!("agent:{agent}")).await;
    assert_eq!(events.iter().filter(|kind| *kind == "agent.reading_changed").count(), 2);

    // Another device read it before, and its message comes only now.
    hub.write(move |tx| mark_read(tx, User, agent, before)).await.unwrap();
    assert_eq!(reading(&hub, agent).await, marked);
    open(&hub, agent).await;
    assert!(!reading(&hub, agent).await.unread);
    mark(&hub, agent).await;
    assert!(reading(&hub, agent).await.unread, "it can be marked again");
}

#[tokio::test]
async fn a_late_message_from_another_device_does_not_undo_the_mark() {
    let hub = hub();
    let (agent, mut runner) = ready_agent(&hub).await;
    talk(&hub, &mut runner, agent, "one").await;
    let shown = seen(&hub).await;
    mark(&hub, agent).await;
    hub.write(move |tx| mark_read(tx, User, agent, shown)).await.unwrap();
    let now = reading(&hub, agent).await;
    assert_eq!((now.unread, now.marked_unread, now.has_news, now.read_to), (true, true, false, shown));
}

#[tokio::test]
async fn the_users_mark_counts_for_a_worker_in_a_project_and_stays_when_it_finishes() {
    let hub = hub();
    let (agent, mut runner, turn) = working_agent(&hub).await;
    let project = Some(ProjectId::generate());
    hub.write(move |tx| set_role(tx, agent, Role::Worker, project)).await.unwrap();
    mark(&hub, agent).await;
    assert!(reading(&hub, agent).await.unread);
    end(&mut runner, turn, Outcome::Finished).await;
    let now = reading(&hub, agent).await;
    assert!(now.unread && now.marked_unread && now.has_news);
}

#[tokio::test]
async fn only_the_user_can_mark_a_chat() {
    let hub = hub();
    let (agent, _runner) = ready_agent(&hub).await;
    let refused = hub.write(move |tx| mark_unread(tx, as_agent(agent), agent)).await;
    assert_eq!(refused.unwrap_err().code(), "user_only");
    let unknown = hub.write(|tx| mark_unread(tx, User, AgentId::generate())).await;
    assert_eq!(unknown.unwrap_err().code(), "agent_not_found");
}
