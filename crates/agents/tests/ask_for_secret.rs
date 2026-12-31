use huxflux_agents::{SecretState, tools, waiting_secrets, waits_for_secret};
use huxflux_policy::{Attempted, Caller};
use huxflux_testkit::Hub;
use serde_json::{Value, json};

use crate::support::{as_agent, hub, ready_agent};

pub(crate) async fn ask(hub: &Hub, caller: Caller, wanted: Value) -> Result<String, String> {
    let asked = hub.write(move |tx| tools().remove(0).call(tx, caller, wanted)).await;
    match asked {
        Ok(Attempted::Done(text)) => Ok(text),
        Ok(Attempted::NotAllowed(decision)) => panic!("{decision:?}"),
        Err(error) => Err(error.code().to_owned()),
    }
}

pub(crate) fn token(host: &str) -> Value {
    json!({ "what": "Token", "why": "To deploy", "hosts": [host] })
}

async fn count(hub: &Hub) -> usize {
    hub.read(waiting_secrets).await.len()
}

#[tokio::test]
async fn the_user_is_asked_once_with_what_the_agent_wants() {
    let hub = hub();
    let (agent, _runner) = ready_agent(&hub).await;
    for _ in 0..2 {
        let said = ask(&hub, as_agent(agent), token("api.example.com")).await.unwrap();
        assert!(said.contains("you will get a message"), "{said}");
    }
    let waiting = hub.read(waiting_secrets).await;
    let [one] = waiting.as_slice() else { panic!("{waiting:?}") };
    assert_eq!((one.agent, one.state, one.wanted.why.as_str()), (agent, SecretState::Waiting, "To deploy"));
    assert_eq!(one.wanted.summary(), "It asks for a secret for api.example.com: Token");
    assert!(hub.read(move |connection| waits_for_secret(connection, agent)).await);
}

#[tokio::test]
async fn an_agent_can_not_bury_the_user_in_requests() {
    let hub = hub();
    let (agent, _runner) = ready_agent(&hub).await;
    for number in 0..5 {
        ask(&hub, as_agent(agent), token(&format!("h{number}.example.com"))).await.unwrap();
    }
    assert_eq!(ask(&hub, as_agent(agent), token("h9.example.com")).await, Err("too_many_requests".into()));
    assert_eq!(count(&hub).await, 5);
}

#[tokio::test]
async fn a_request_that_makes_no_sense_is_refused() {
    let hub = hub();
    let (agent, _runner) = ready_agent(&hub).await;
    for (wanted, code) in [
        (token("*.example.com"), "invalid_secret_request"),
        (json!({ "what": "Token", "why": "To deploy" }), "invalid_secret_request"),
        (json!({ "what": "Token", "why": "To deploy", "secret": "x" }), "invalid_arguments"),
        (json!({ "what": "Path", "why": "To deploy", "variable": "PATH" }), "invalid_credential"),
    ] {
        assert_eq!(ask(&hub, as_agent(agent), wanted.clone()).await, Err(code.into()), "{wanted}");
    }
    assert_eq!(ask(&hub, Caller::User, token("a.example.com")).await, Err("agents_only".into()));
    assert_eq!(count(&hub).await, 0);
}
