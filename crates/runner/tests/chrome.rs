//! How an agent gets a tab in the user's own Chrome. What happens in there is tested in `chrome` and `cli`.
#![cfg(target_os = "linux")]

use huxflux_agents::Activity;
use huxflux_hux::{DONE, FAILED};
use huxflux_kernel::AgentId;
use huxflux_policy::{Caller::User, Scope};
use huxflux_profiles::{Access, set_access};
use huxflux_protocol::{Browser, RunsIn};
use huxflux_runner::Setup;

use crate::{
    browser::notices,
    hux::{command, hux, sockets},
    limits::{limits, said},
    support::{LIMITED, Machine},
    tools::with_tools,
};

fn with_limits(setup: &mut Setup) {
    hux(setup);
    limits(setup);
}

async fn give(machine: &Machine, agent: AgentId) {
    let (runs_in, level) = LIMITED;
    let access = Some(Access { runs_in, level, profile: None, browser: Browser::Chrome });
    machine.hub.write(move |tx| set_access(tx, User, Scope::Agent(agent), access)).await.unwrap();
}

#[tokio::test]
async fn an_agent_hears_of_it_and_the_hub_decides_before_anything_reaches_chrome() {
    let machine = with_tools("", with_limits).await;
    let agent = machine.agent().await;
    give(&machine, agent).await;
    let told = said(&machine, agent, "note").await;
    assert!(told.contains("the user's own Chrome. Run `hux browser`"), "{told}");
    assert_eq!(notices(&machine, agent).await, [] as [String; 0]);
    let found = sockets(&machine).await;
    let (code, help) = command(&found[0], &["browser"]).await;
    assert!(code == DONE && help.contains("you do as the user"), "{help}");
    let (code, local) = command(&found[0], &["browser", "open", "localhost:3000"]).await;
    assert!(code == FAILED && local.contains("only open sites on the internet"), "{local}");
    // This hub allows nothing, because it has no such tool. Chrome would say that it isn't open.
    for words in [&["browser", "look"] as &[_], &["browser", "open", "a.dev"]] {
        let (code, refused) = command(&found[0], words).await;
        assert!(code == FAILED && refused.contains("no tool called use_site"), "{refused}");
    }
}

/// It can't run what the user allowed for their own computer at all.
#[tokio::test]
async fn in_a_sandbox_the_agent_does_not_even_start() {
    let machine = with_tools("", |setup| {
        with_limits(setup);
        setup.sandbox = Some(RunsIn::LocalSandbox);
    })
    .await;
    let agent = machine.agent().await;
    give(&machine, agent).await;
    machine.say(agent, "say x").await;
    machine.until_activity(agent, Activity::Idle).await;
    assert_eq!(machine.outcome(agent).await, ("failed".into(), Some("limits_unavailable".into())));
    assert_eq!(sockets(&machine).await.len(), 0);
}
