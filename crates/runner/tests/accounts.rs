//! Several logins for one harness on a real runner. Every login in here is made up.
#![cfg(unix)]

use std::path::PathBuf;

use huxflux_agents::NewAgent;
use huxflux_harness::{Accounts, Harness, Needs, OwnFolder};
use huxflux_kernel::{Account, AgentId, Error, Result, TerminalId};
use huxflux_machines::add_account;
use huxflux_policy::Caller::User;
use huxflux_protocol::{
    LIST_TERMINALS, ListTerminals, OPEN_SIGN_IN, OpenSignIn, READ_TERMINAL, RunsIn, SIGN_OUT, SignOut,
    Terminal, TerminalOutput, TerminalPlace, TerminalSize,
};
use huxflux_runner::Setup;
use tokio::{fs, time::timeout};

use crate::{
    limits::{harness, limited, limits, said},
    support::{CLOSED, HIDDEN, LIMITED, Machine, SOON, fake, limit},
    tools::with_tools,
};

/// Keeps its login, its conversations and the user's settings in one folder, as they do.
fn with_accounts(sign_out: Option<&str>) -> Harness {
    let accounts = Accounts {
        environment: [("FAKE".into(), "{home}/.fake".into())].into(),
        login: vec![".fake/login".into()],
        not_shared: vec![".fake/secret-settings".into()],
        sign_out: sign_out.map(Into::into),
    };
    let protect = ["settings", "skills/", "secret-settings"].map(Into::into).into();
    let folder = OwnFolder { protect, ..OwnFolder::default() };
    Harness {
        accounts: Some(accounts),
        needs: Some(Needs { folders: [(".fake".into(), folder)].into(), ..Needs::default() }),
        sign_in: Some("echo made-up > \"$FAKE/login\"".into()),
        ..fake("fake", "")
    }
}

struct World {
    machine: Machine,
    user: PathBuf,
    work: Account,
    other: Account,
}

const SIGN_OUT_COMMAND: &str = "echo of-the-harness; rm \"$FAKE/login\"";

async fn user_files(setup: &Setup) {
    let own = setup.user_home.join(".fake");
    fs::create_dir_all(own.join("skills")).await.unwrap();
    for (name, text) in
        [("settings", "mine"), ("skills/one", "skill"), ("secret-settings", "key"), ("login", "first")]
    {
        fs::write(own.join(name), text).await.unwrap();
    }
}

async fn world_on(machine: Machine) -> World {
    user_files(&machine.setup).await;
    let id = machine.id;
    let add = async |name: &'static str| {
        let adding = async {
            loop {
                // The hub learns what the machine has soon after it connects.
                match machine.hub.store.write(move |tx| add_account(tx, User, id, "fake", name)).await {
                    Ok(id) => return Account::Added(id),
                    Err(_) => tokio::task::yield_now().await,
                }
            }
        };
        timeout(SOON, adding).await.unwrap()
    };
    let (work, other) = (add("Work").await, add("Other").await);
    World { user: machine.setup.user_home.clone(), machine, work, other }
}

fn with_path(setup: &mut Setup) {
    setup.path.extend(["/usr/bin".into(), "/bin".into()]);
}

async fn world() -> World {
    let change = |setup: &mut Setup| {
        with_path(setup);
        harness(setup, &with_accounts(Some(SIGN_OUT_COMMAND)));
    };
    world_on(Machine::start("", change).await).await
}

impl World {
    async fn agent(&self, account: Account) -> AgentId {
        self.machine.try_create(NewAgent { account: Some(account), ..self.machine.new_agent() }).await
    }

    async fn shell(&self, agent: AgentId, command: &str) -> String {
        said(&self.machine, agent, &format!("shell exec 2>&1; {command}")).await
    }

    async fn ask<T: serde::de::DeserializeOwned>(
        &self,
        kind: &'static str,
        content: &(impl serde::Serialize + Sync),
    ) -> Result<T> {
        self.machine.hub.live.ask(self.machine.id, kind, content, SOON).await
    }

    fn folders(&self, account: Account) -> PathBuf {
        self.machine.setup.home.join("accounts").join(account.to_string())
    }

    async fn sign_in(&self, account: Account) -> Terminal {
        let size = TerminalSize { columns: 80, rows: 24 };
        let new = OpenSignIn { id: TerminalId::generate(), harness: "fake".into(), account, size };
        let opened: Terminal = self.ask(OPEN_SIGN_IN, &new).await.unwrap();
        let place = TerminalPlace { workspace: None, terminal: opened.id };
        let ended = async {
            loop {
                let read = huxflux_protocol::ReadTerminal { place, after: u64::MAX, wait_ms: 1000 };
                let output: TerminalOutput = self.ask(READ_TERMINAL, &read).await.unwrap();
                if output.ended.is_some() {
                    return;
                }
            }
        };
        timeout(SOON, ended).await.unwrap();
        opened
    }

    async fn sign_out(&self, account: Account) -> Result<(), Error> {
        let Account::Added(account) = account else { panic!() };
        self.ask(SIGN_OUT, &SignOut { harness: "fake".into(), account }).await
    }
}

#[tokio::test]
async fn logins_and_conversations_are_apart_and_settings_are_the_same() {
    let world = world().await;
    let all = [Account::First, world.work, world.other];
    let mut agents = Vec::new();
    for account in all {
        agents.push(world.agent(account).await);
    }
    assert_eq!(world.shell(agents[0], "echo \"${FAKE:-usual}\"").await, "usual\n[0]");
    for (agent, name) in [(agents[1], "work"), (agents[2], "other")] {
        let settings = "cat $FAKE/settings $FAKE/skills/one; cat $FAKE/login; cat $FAKE/secret-settings";
        let seen = world.shell(agent, settings).await;
        assert!(seen.starts_with("mineskill") && !seen.contains("first") && !seen.contains("key"), "{seen}");
        world.shell(agent, &format!("echo {name} > $FAKE/login; echo {name} > $FAKE/conversation")).await;
    }
    for (agent, name) in [(agents[1], "work"), (agents[2], "other")] {
        let seen = world.shell(agent, "cat $FAKE/login $FAKE/conversation").await;
        assert_eq!(seen, format!("{name}\n{name}\n[0]"));
    }
    assert_eq!(fs::read_to_string(world.user.join(".fake/login")).await.unwrap(), "first");
    assert!(!world.user.join(".fake/conversation").exists());

    // Also a skill that comes later, and a setting that goes away.
    fs::write(world.user.join(".fake/skills/two"), "new").await.unwrap();
    fs::remove_file(world.user.join(".fake/settings")).await.unwrap();
    let agent = world.agent(world.work).await;
    assert_eq!(
        world.shell(agent, "cat $FAKE/skills/two; [ -L $FAKE/settings ] || echo gone").await,
        "newgone\n[0]"
    );
}

#[tokio::test]
async fn a_login_that_a_harness_writes_anew_reaches_the_agents_with_limits() {
    let world = world().await;
    let agent = world.agent(world.work).await;
    world.shell(agent, "echo renewed > $FAKE/next; mv $FAKE/next $FAKE/login").await;
    let again = world.agent(world.work).await;
    assert_eq!(
        world.shell(again, "cat $FAKE/login; [ -L $FAKE/login ] && echo link").await,
        "renewed\nlink\n[0]"
    );
    let kept = world.folders(world.work).join("login/.fake/login");
    assert_eq!(fs::read_to_string(kept).await.unwrap(), "renewed\n");
}

#[tokio::test]
async fn with_limits_an_agent_has_its_own_login_and_nothing_of_the_other_accounts() {
    let change = |setup: &mut Setup| harness(setup, &with_accounts(Some(SIGN_OUT_COMMAND)));
    let world = world_on(limited(change).await).await;
    for (account, text) in [(world.work, "work-login"), (world.other, "other-login")] {
        world.agent(account).await;
        let kept = world.folders(account).join("login/.fake");
        fs::create_dir_all(&kept).await.unwrap();
        fs::write(kept.join("login"), text).await.unwrap();
    }
    let agent = world.agent(world.work).await;
    let seen = world.shell(agent, "cat $FAKE/login $FAKE/settings $FAKE/skills/one").await;
    assert_eq!(seen, "work-loginmineskill[0]");
    assert_eq!(world.shell(agent, "printf renewed > $FAKE/login").await, "[0]");
    let kept = world.folders(world.work).join("login/.fake/login");
    assert_eq!(fs::read_to_string(&kept).await.unwrap(), "renewed", "the login can be renewed");

    let theirs = world.folders(world.other);
    for closed in [theirs.join("login/.fake/login"), theirs.clone(), world.user.join(".fake/login")] {
        let seen = world.shell(agent, &format!("cat {0} || ls {0}", closed.display())).await;
        assert!(seen.contains(HIDDEN) && !seen.contains("other-login"), "{}: {seen}", closed.display());
    }
    let conversations = world.folders(world.work).join("home/.fake");
    let seen = world.shell(agent, &format!("ls {}", conversations.display())).await;
    assert!(seen.contains(HIDDEN), "those without limits: {seen}");
    let change = world.shell(agent, "echo x > $FAKE/skills/one").await;
    assert!(change.contains(CLOSED) || change.contains("Permission denied"), "{change}");
    assert_eq!(fs::read_to_string(world.user.join(".fake/skills/one")).await.unwrap(), "skill");
}

#[tokio::test]
async fn a_link_of_an_agent_with_limits_is_gone_before_the_next_program_starts() {
    let change = |setup: &mut Setup| harness(setup, &with_accounts(Some(SIGN_OUT_COMMAND)));
    let world = world_on(limited(change).await).await;
    let agent = world.agent(world.work).await;
    world.shell(agent, "true").await;
    let real = world.folders(world.work).join("login/.fake");
    let target = world.user.join("secret");
    let plant = format!("rm -f {0}/login; ln -s {1} {0}/login", real.display(), target.display());
    world.shell(agent, &plant).await;
    assert!(fs::symlink_metadata(real.join("login")).await.unwrap().is_symlink(), "the attack works");
    let before = fs::read_to_string(&target).await.unwrap();
    world.sign_in(world.work).await;
    assert_eq!(fs::read_to_string(&target).await.unwrap(), before);
    assert!(!fs::symlink_metadata(real.join("login")).await.unwrap().is_symlink());
}

#[tokio::test]
async fn the_user_signs_in_to_an_account_in_a_terminal_that_no_workspace_has() {
    let world = world().await;
    let opened = world.sign_in(world.work).await;
    assert_eq!((opened.title.as_str(), opened.limited), ("Sign in to Fake", false));
    let agent = world.agent(world.work).await;
    assert_eq!(world.shell(agent, "cat $FAKE/login").await, "made-up\n[0]");
    assert_eq!(fs::read_to_string(world.user.join(".fake/login")).await.unwrap(), "first");

    let list = async |workspace| -> Vec<Terminal> {
        world.ask(LIST_TERMINALS, &ListTerminals { workspace }).await.unwrap()
    };
    assert_eq!(list(None).await.len(), 1);
    let workspace = crate::support::workspace_of(&world.machine, agent).await.id;
    assert_eq!(list(Some(workspace)).await, []);
    let place = TerminalPlace { workspace: Some(workspace), terminal: opened.id };
    let read = huxflux_protocol::ReadTerminal { place, after: 0, wait_ms: 0 };
    let refused = world.ask::<TerminalOutput>(READ_TERMINAL, &read).await;
    assert_eq!(refused.unwrap_err().code(), "terminal_not_found", "someone with the workspace can't read it");
}

#[tokio::test]
async fn signing_out_is_up_to_the_harness_and_only_of_this_account() {
    let world = world().await;
    for account in [world.work, world.other] {
        world.sign_in(account).await;
    }
    world.sign_out(world.work).await.unwrap();
    let login = |account| world.folders(account).join("login/.fake/login");
    assert!(!login(world.work).exists() && login(world.other).exists());
    assert!(world.user.join(".fake/login").exists() && world.folders(world.work).join("home/.fake").exists());
    let failed = world.sign_out(world.work).await.unwrap_err();
    assert_eq!(failed.code(), "sign_out_failed", "its command failed");
    assert!(!failed.message().contains("of-the-harness"), "{failed}");
}

#[tokio::test]
async fn without_a_command_nothing_is_guessed() {
    let change = |setup: &mut Setup| harness(setup, &with_accounts(None));
    let world = world_on(Machine::start("", change).await).await;
    world.sign_in(world.work).await;
    assert_eq!(world.sign_out(world.work).await.unwrap_err().code(), "no_sign_out");
    assert!(world.folders(world.work).join("login/.fake/login").exists());
}

#[tokio::test]
async fn a_sandbox_has_one_account() {
    let machine = with_tools("", |setup| {
        limits(setup);
        setup.sandbox = Some(RunsIn::LocalSandbox);
        harness(setup, &with_accounts(None));
    })
    .await;
    limit(&machine.hub, LIMITED).await;
    let size = TerminalSize { columns: 80, rows: 24 };
    let account = Account::Added(huxflux_kernel::AccountId::generate());
    let new = OpenSignIn { id: TerminalId::generate(), harness: "fake".into(), account, size };
    let refused = async {
        loop {
            let refused = machine.hub.live.ask::<Terminal>(machine.id, OPEN_SIGN_IN, &new, SOON).await;
            match refused.unwrap_err().code() {
                "machine_not_connected" => tokio::task::yield_now().await,
                code => return code.to_owned(),
            }
        }
    };
    assert_eq!(timeout(SOON, refused).await.unwrap(), "accounts_unsupported");
}
