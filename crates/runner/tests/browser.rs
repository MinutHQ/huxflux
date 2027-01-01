//! How an agent gets a browser. Here a script stands for it. Real ones are in `pages` and `cli`.
#![cfg(target_os = "linux")]

use std::{os::unix::fs::PermissionsExt, time::Duration};

use huxflux_harness::ToolsAs;
use huxflux_hux::{DONE, FAILED};
use huxflux_kernel::AgentId;
use huxflux_pages::{Driver, Programs};
use huxflux_policy::{Caller::User, Scope};
use huxflux_profiles::{Access, set_access};
use huxflux_protocol::{Browser, RunsIn};
use huxflux_runner::Setup;
use tokio::time::{sleep, timeout};

use crate::{
    hux::{command, hux, sockets},
    limits::{limits, said},
    support::{Choice, FULL, LIMITED, Machine, SOON},
    tools::with_tools,
};

const HINT: &str = "You have a browser to test web pages with. Run `hux browser` in your shell to see how.)";

/// Says what it was asked.
const SCRIPT: &str = "#!/bin/sh\necho \"$@\" for a page; [ \"$1\" != click ]\n";

fn with_browser(setup: &mut Setup) {
    hux(setup);
    limits(setup);
    let script = setup.home.parent().unwrap().join("driver");
    #[expect(clippy::disallowed_methods, reason = "nothing runs yet")]
    {
        std::fs::write(&script, SCRIPT).unwrap();
        std::fs::set_permissions(&script, PermissionsExt::from_mode(0o755)).unwrap();
    }
    setup.browser = Programs { driver: Some(script), browser: Some("/bin/true".into()) };
    setup.driver = Some(Driver::built_in().unwrap());
}

async fn turn_on(machine: &Machine, (runs_in, level): Choice) {
    let access = Some(Access { runs_in, level, profile: None, browser: Browser::Own });
    machine.hub.write(move |tx| set_access(tx, User, Scope::Default, access)).await.unwrap();
}

pub(crate) async fn notices(machine: &Machine, agent: AgentId) -> Vec<String> {
    let sql =
        "SELECT json_extract(content, '$.text') FROM agents_entries WHERE agent = ?1 AND kind = 'notice'";
    let read = move |connection: &rusqlite::Connection| {
        let mut statement = connection.prepare(sql)?;
        let rows = statement.query_map([agent.to_string()], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    };
    machine.hub.read(read).await
}

async fn told(machine: &Machine) -> Vec<String> {
    let sql = "SELECT kind FROM events WHERE kind LIKE 'workspace.browser%' ORDER BY seq";
    let read = move |connection: &rusqlite::Connection| {
        let mut statement = connection.prepare(sql)?;
        let rows = statement.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    };
    machine.hub.read(read).await
}

#[tokio::test]
async fn without_the_users_choice_an_agent_hears_of_no_browser() {
    let machine = with_tools("", with_browser).await;
    let agent = machine.agent().await;
    assert_eq!(said(&machine, agent, "tools\nnote").await, "knock");
    assert_eq!(sockets(&machine).await.len(), 0);
}

#[tokio::test]
#[ignore = "needs a system where a browser can make its own sandbox"]
async fn an_agent_uses_a_browser_when_the_user_turned_it_on() {
    let machine = with_tools("", with_browser).await;
    let agent = machine.agent().await;
    turn_on(&machine, FULL).await;
    assert_eq!(said(&machine, agent, "tools\nnote").await, format!("knock{HINT}"));
    assert_eq!(notices(&machine, agent).await, [] as [String; 0], "browsers can't be tested here");
    let found = sockets(&machine).await;
    let [socket] = found.as_slice() else { panic!("{found:?}") };
    let (code, list) = command(socket, &[]).await;
    assert!(code == DONE && list.contains("\n  browser  ") && list.contains("\n  knock  "), "{list}");
    let (code, help) = command(socket, &["browser"]).await;
    assert!(code == DONE && help.contains("never a permission"), "{help}");

    let (code, early) = command(socket, &["browser", "look"]).await;
    assert!(code == FAILED && early.contains("hux browser open"), "{early}");
    let (code, opened) = command(socket, &["browser", "open", "a.dev"]).await;
    assert!(code == DONE && opened.ends_with("\nopen https://a.dev/ for a page\n"), "{opened}");
    let opened = async {
        while told(&machine).await != ["workspace.browser_opened"] {
            sleep(Duration::from_millis(5)).await;
        }
    };
    timeout(SOON, opened).await.expect("clients hear of it");
    let (code, text) = command(socket, &["browser", "type", "e3", "--json"]).await;
    assert!(code == DONE && text.ends_with("fill @e3 -- --json for a page\n"), "{text}");
    let (code, failed) = command(socket, &["browser", "click", "3"]).await;
    assert!(code == FAILED && failed.contains("click @e3"), "{failed}");
}

#[tokio::test]
#[ignore = "needs a system where a browser can make its own sandbox"]
async fn it_also_works_without_tools_of_the_hub_and_with_commands_only() {
    let machine = Machine::start("", with_browser).await;
    turn_on(&machine, LIMITED).await;
    let agent = machine.agent().await;
    assert!(said(&machine, agent, "note").await.contains(HINT));
    let (code, list) = command(&sockets(&machine).await[0], &[]).await;
    assert!(code == DONE && list.contains("\n  browser  ") && !list.contains("knock"), "{list}");
    let (code, no) = command(&sockets(&machine).await[0], &["knock"]).await;
    assert!(code != DONE && no.contains("no tool called knock"), "{no}");

    let machine = with_tools("", |setup| {
        with_browser(setup);
        let fake = setup.harnesses.named("fake").unwrap().clone();
        let fake = serde_json::to_string(&[huxflux_harness::Harness { tools: ToolsAs::Commands, ..fake }]);
        setup.harnesses.add(&fake.unwrap()).unwrap();
    })
    .await;
    turn_on(&machine, FULL).await;
    let agent = machine.agent().await;
    let told = said(&machine, agent, "note").await;
    assert!(told.contains("Tools of Huxflux") && !told.contains(HINT), "one hint is enough: {told}");
}

/// The agent works all the same, and the user hears why.
async fn has_none(change: impl FnOnce(&mut Setup), expected: &str) {
    let machine = with_tools("", |setup| {
        with_browser(setup);
        change(setup);
    })
    .await;
    turn_on(&machine, FULL).await;
    let agent = machine.agent().await;
    assert_eq!(said(&machine, agent, "say x\nnote").await, "x");
    let notices = notices(&machine, agent).await;
    assert!(notices.len() == 1 && notices[0].contains(expected), "{expected}: {notices:?}");
}

#[tokio::test]
async fn there_is_no_browser_where_it_could_not_be_limited() {
    has_none(|setup| setup.restricted = None, "can't restrict").await;
    has_none(|setup| setup.sandbox = Some(RunsIn::LocalSandbox), "in a sandbox").await;
}

#[tokio::test]
#[ignore = "needs a system where a browser can make its own sandbox"]
async fn the_user_is_told_what_to_install() {
    has_none(|setup| setup.browser.driver = Some("/not/here".into()), "npm install -g").await;
    has_none(|setup| setup.browser.browser = Some("/not/here".into()), "A browser is missing").await;
}
