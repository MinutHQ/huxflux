use std::collections::BTreeMap;

use huxflux_agents::{NewAgent, NewChats, create_agent, new_chats, set_new_chats, settings};
use huxflux_kernel::{AgentId, MachineId};
use huxflux_policy::{Attempted, Caller};
use huxflux_testkit::Hub;
use serde_json::{Value, json};

use crate::support::{a_bot, as_agent, bot_rights, hub, load, new_agent};

fn chosen(all: &[(&str, &str)]) -> BTreeMap<String, Value> {
    all.iter().map(|(name, value)| ((*name).to_owned(), json!(value))).collect()
}

fn defaults(harness: Option<&str>, settings: &[(&str, &str)]) -> NewChats {
    NewChats { harness: harness.map(Into::into), settings: chosen(settings) }
}

async fn set(hub: &Hub, caller: Caller, new: NewChats) -> Result<(), &'static str> {
    hub.write(move |tx| set_new_chats(tx, caller, new)).await.map_err(|error| error.code())
}

fn without(machine: MachineId, settings: &[(&str, &str)]) -> NewAgent {
    NewAgent { harness: String::new(), settings: chosen(settings), ..new_agent(machine, "Ada") }
}

async fn start(hub: &Hub, caller: Caller, new: NewAgent) -> Result<AgentId, &'static str> {
    match hub.write(move |tx| create_agent(tx, caller, new)).await {
        Ok(Attempted::Done(id)) => Ok(id),
        Ok(Attempted::NotAllowed(_)) => panic!("not allowed"),
        Err(error) => Err(error.code()),
    }
}

async fn settings_of(hub: &Hub, id: AgentId) -> BTreeMap<String, Value> {
    hub.read(move |connection| settings(connection, id)).await.chosen
}

#[tokio::test]
async fn a_chat_that_names_no_harness_gets_the_defaults_under_its_own_settings() {
    let hub = hub();
    let machine = hub.pair().await;
    assert_eq!(start(&hub, Caller::User, without(machine, &[])).await, Err("no_harness"));
    let new = defaults(Some(" codex "), &[("model", "large"), ("mode", "plan")]);
    set(&hub, Caller::User, new).await.unwrap();

    let all = start(&hub, Caller::User, without(machine, &[])).await.unwrap();
    assert_eq!(load(&hub, all).await.harness, "codex");
    assert_eq!(settings_of(&hub, all).await, chosen(&[("model", "large"), ("mode", "plan")]));
    let some = start(&hub, Caller::User, without(machine, &[("model", "small")])).await.unwrap();
    assert_eq!(settings_of(&hub, some).await, chosen(&[("model", "small"), ("mode", "plan")]));

    let named = start(&hub, Caller::User, new_agent(machine, "Bob")).await.unwrap();
    assert_eq!(load(&hub, named).await.harness, "claude");
    assert_eq!(settings_of(&hub, named).await, BTreeMap::new(), "they are for the other harness");
}

#[tokio::test]
async fn they_are_for_the_user_alone() {
    let hub = hub();
    let machine = hub.pair().await;
    let agent = as_agent(AgentId::generate());
    assert_eq!(set(&hub, agent, defaults(Some("codex"), &[])).await, Err("user_only"));
    assert_eq!(set(&hub, Caller::User, defaults(None, &[("model", "large")])).await, Err("no_harness"));
    set(&hub, Caller::User, defaults(Some("claude"), &[])).await.unwrap();
    let bot = Caller::Outside(a_bot(&hub, "Helper", bot_rights(machine)).await);
    assert_eq!(start(&hub, bot, without(machine, &[])).await, Err("no_harness"));
    set(&hub, Caller::User, NewChats::default()).await.unwrap();
    assert_eq!(hub.read(new_chats).await, NewChats::default());
    assert_eq!(hub.events_about("new_chats").await, ["new_chats.changed"; 2]);
}
