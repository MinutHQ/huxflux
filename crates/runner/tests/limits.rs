//! Agents and checks with limits, from the hub's choice to what the program can do.
#![cfg(unix)]

use std::{os::unix::fs::PermissionsExt, path::Path};

use crate::{
    support::{
        CLOSED, CLOUD, FULL, HIDDEN, LIMITED, LIMITER, LOCAL, Machine, add, fake, git, limit, repository,
        wait_while, workspace_of,
    },
    tools::with_tools,
};
use huxflux_agents::NewAgent;
use huxflux_harness::{Harness, LoginAt, Needs, OwnFolder, SharedLogin};
use huxflux_hux::{INSIDE, run_inside};
use huxflux_kernel::{AgentId, ProfileId};
use huxflux_policy::{Caller::User, Scope};
use huxflux_profiles::{Access, ProfileContent, create_profile, set_access};
use huxflux_protocol::{AccessLevel, Network, RunsIn};
use huxflux_runner::Setup;
use huxflux_sandbox::Tool;
use huxflux_workspaces::WorkspaceState;
use tokio::fs;

const SECRET: &str = "the-users-secret";

#[expect(clippy::disallowed_methods, reason = "this is `hux` then, and not a test")]
pub(crate) fn hux_if_asked() {
    if let Ok(plan) = std::env::var(INSIDE) {
        std::process::exit(run_inside(&plan).unwrap().into());
    }
}

pub(crate) fn limits(setup: &mut Setup) {
    setup.path.extend(["/usr/bin".into(), "/bin".into()]);
    setup.restricted = Some(Tool {
        program: LIMITER.into(),
        helper: std::env::current_exe().unwrap(),
        helper_arguments: ["inside", "--exact", "--nocapture"].map(Into::into).into(),
        certificates: None,
    });
}

fn harness(setup: &mut Setup, harness: &Harness) {
    setup.harnesses.add(&serde_json::to_string(&[harness]).unwrap()).unwrap();
}

/// A machine whose agents have limits, and a file of its user.
pub(crate) async fn limited(change: impl FnOnce(&mut Setup)) -> Machine {
    let machine = with_tools("", |setup| {
        limits(setup);
        change(setup);
    })
    .await;
    if let Err(why) = machine.setup.restricted.as_ref().unwrap().check().await {
        panic!("The limits can't be tested here, which is not a pass. {why}");
    }
    fs::write(machine.files.path().join("secret"), SECRET).await.unwrap();
    limit(&machine.hub, LIMITED).await;
    machine
}

/// What the agent said last.
pub(crate) async fn said(machine: &Machine, agent: AgentId, message: &str) -> String {
    machine.say(agent, message).await;
    let outcome = machine.outcome(agent).await;
    assert_eq!(outcome.0, "finished", "{outcome:?}");
    machine.texts(agent).await.pop().unwrap()
}

fn limited_by(profile: Option<ProfileId>) -> Access {
    Access { runs_in: RunsIn::Machine, level: AccessLevel::Limited, profile, browser: false }
}

fn read(path: &Path) -> String {
    format!("shell cat {}", path.display())
}

#[tokio::test]
async fn an_agent_works_in_its_folder_and_sees_nothing_else() {
    let machine = limited(|_| {}).await;
    let agent = machine.agent().await;
    assert_eq!(said(&machine, agent, "tools").await, "knock");
    assert_eq!(said(&machine, agent, "shell echo x > a && cat a").await, "x\n[0]");
    let folder = workspace_of(&machine, agent).await.folder.unwrap();
    assert_eq!(fs::read_to_string(Path::new(&folder).join("a")).await.unwrap(), "x\n");
    for file in ["secret", "huxflux/runner.db"] {
        let answer = said(&machine, agent, &read(&machine.files.path().join(file))).await;
        assert!(answer.contains(HIDDEN), "{file}: {answer}");
    }
    let other = said(&machine, agent, "shell ls ..").await;
    assert_eq!(other.lines().count(), 2, "other workspaces are hidden: {other}");
}

async fn let_read(machine: &Machine, agent: AgentId, path: &str) {
    let read = vec![path.into()];
    let profile = ProfileContent { name: "Mine".into(), read, ..ProfileContent::default() };
    let choose = move |tx: &mut huxflux_store::Tx<'_>| {
        let profile = Some(create_profile(tx, User, profile)?);
        set_access(tx, User, Scope::Agent(agent), Some(limited_by(profile)))
    };
    machine.hub.write(choose).await.unwrap();
}

/// The runner reads files for the agent, without its limits. So no link in the workspace may lead out of it.
#[tokio::test]
async fn an_agent_can_not_link_a_file_from_outside_into_its_folder() {
    let machine = limited(|_| {}).await;
    let agent = machine.agent().await;
    fs::write(machine.files.path().join("open"), "open").await.unwrap();
    let_read(&machine, agent, "~/open").await;
    for (file, why) in [("secret", "no such file"), ("open", "cross-device")] {
        let link = format!("shell ln {} mine 2>&1", machine.files.path().join(file).display());
        assert!(said(&machine, agent, &link).await.to_lowercase().contains(why), "{link}");
    }
    assert!(said(&machine, agent, "shell ls").await.lines().all(|name| name != "mine"));
}

#[tokio::test]
async fn a_new_choice_applies_from_the_next_turn() {
    let machine = limited(|_| {}).await;
    let (agent, secret) = (machine.agent().await, machine.files.path().join("secret"));
    assert!(!said(&machine, agent, &read(&secret)).await.contains(SECRET));
    limit(&machine.hub, FULL).await;
    assert!(said(&machine, agent, &read(&secret)).await.contains(SECRET));
    limit(&machine.hub, LIMITED).await;
    assert!(!said(&machine, agent, &read(&secret)).await.contains(SECRET));

    let_read(&machine, agent, "~/secret").await;
    assert!(said(&machine, agent, &read(&secret)).await.contains(SECRET));
    let change = said(&machine, agent, &format!("shell echo no > {}", secret.display())).await;
    assert!(change.contains(CLOSED), "{change}");
}

#[tokio::test]
async fn an_agent_never_starts_with_fewer_limits_than_chosen() {
    let machine = with_tools("", |setup| {
        limits(setup);
        setup.restricted.as_mut().unwrap().program = "/not/here/bwrap".into();
    })
    .await;
    let agent = machine.agent().await;
    wait_while(&machine, agent, WorkspaceState::Preparing).await;
    let marker = machine.files.path().join("started");
    for choice in [LIMITED, LOCAL, CLOUD, (RunsIn::LocalSandbox, AccessLevel::Full)] {
        limit(&machine.hub, choice).await;
        machine.say(agent, &format!("shell touch {}", marker.display())).await;
        let outcome = machine.outcome(agent).await;
        assert_eq!(outcome, ("failed".into(), Some("limits_unavailable".into())), "{choice:?}");
    }
    assert!(!fs::try_exists(marker).await.unwrap());
    let sql = "SELECT failure_message FROM agents_turns ORDER BY id LIMIT 1";
    let read = move |connection: &rusqlite::Connection| Ok(connection.query_row(sql, [], |row| row.get(0))?);
    let reason: String = machine.hub.read(read).await;
    assert!(reason.contains("Install") && reason.contains("bubblewrap"), "{reason}");
}

/// Someone outside holds the limits there, so only an agent that was given those may start.
#[tokio::test]
async fn in_a_sandbox_only_its_own_limits_are_accepted() {
    for (own, other) in
        [(RunsIn::LocalSandbox, RunsIn::CloudSandbox), (RunsIn::CloudSandbox, RunsIn::LocalSandbox)]
    {
        let machine = limited(|setup| setup.sandbox = Some(own)).await;
        limit(&machine.hub, (own, AccessLevel::Limited)).await;
        let agent = machine.agent().await;
        // Full access to a machine is less here than what the user chose.
        for choice in [(own, AccessLevel::Limited), (own, AccessLevel::Full), FULL] {
            limit(&machine.hub, choice).await;
            assert!(said(&machine, agent, "shell echo $((40 + 2))").await.contains("42"), "{choice:?}");
        }
        for choice in [LIMITED, (other, AccessLevel::Limited), (other, AccessLevel::Full)] {
            limit(&machine.hub, choice).await;
            machine.say(agent, "say x").await;
            let outcome = machine.outcome(agent).await;
            assert_eq!(outcome, ("failed".into(), Some("limits_unavailable".into())), "{choice:?}");
        }
    }
}

#[tokio::test]
async fn in_a_sandbox_the_login_is_shared_and_nothing_else() {
    let shared =
        |at| SharedLogin { at, environment: [("KEEP".into(), "file".into())].into(), closed: Vec::new() };
    let moved =
        Harness { shared_login: Some(shared(LoginAt::Variable("LOGIN_AT".into()))), ..fake("moved", "") };
    let linked =
        Harness { shared_login: Some(shared(LoginAt::Link(".mine/login".into()))), ..fake("linked", "") };
    let machine = with_tools("", |setup| {
        limits(setup);
        setup.sandbox = Some(RunsIn::LocalSandbox);
        setup.user_home = setup.home.join("user");
        setup.logins = Some(setup.home.join("logins"));
        for one in [&moved, &linked] {
            harness(setup, one);
        }
    })
    .await;
    limit(&machine.hub, LOCAL).await;
    let (home, logins) = (machine.setup.user_home.clone(), machine.setup.logins.clone().unwrap());
    fs::create_dir_all(logins.join("linked")).await.unwrap();
    fs::create_dir_all(logins.join("moved")).await.unwrap();
    let start =
        async |name: &str| machine.try_create(NewAgent { harness: name.into(), ..machine.new_agent() }).await;

    let agent = start("moved").await;
    let said_there = said(&machine, agent, "shell echo $LOGIN_AT $KEEP").await;
    assert!(said_there.contains(&format!("{} file", logins.join("moved").display())), "{said_there}");

    let agent = start("linked").await;
    let file = home.join(".mine/login");
    let save = format!("shell echo new > {}", file.display());
    said(&machine, agent, &save).await;
    assert_eq!(fs::read_to_string(logins.join("linked/login")).await.unwrap(), "new\n");
    assert!(!logins.join("moved/login").exists());
    // Signing out removes the link. A login that the user makes only for this sandbox stays.
    fs::remove_file(&file).await.unwrap();
    fs::write(&file, "own").await.unwrap();
    said(&machine, start("linked").await, &save).await;
    assert_eq!(fs::read_to_string(&file).await.unwrap(), "new\n");
    assert!(!fs::symlink_metadata(&file).await.unwrap().is_symlink());
}

#[tokio::test]
async fn a_harness_whose_needs_are_unknown_runs_only_without_limits() {
    let machine = limited(|setup| harness(setup, &Harness { needs: None, ..fake("fake", "") })).await;
    let agent = machine.agent().await;
    machine.say(agent, "say x").await;
    assert_eq!(machine.outcome(agent).await.1.as_deref(), Some("limits_unavailable"));
}

#[tokio::test]
async fn the_login_is_shared_and_conversations_and_settings_are_not() {
    let own = OwnFolder {
        changes: vec!["login.json".into()],
        private: vec!["history/".into()],
        protect: vec!["settings.json".into(), "hooks/".into()],
    };
    let needs = Needs { folders: [(".fake".to_owned(), own)].into(), hosts: Vec::new() };
    let machine = limited(|setup| harness(setup, &Harness { needs: Some(needs), ..fake("fake", "") })).await;
    let home = machine.files.path().join(".fake");
    fs::create_dir_all(home.join("history")).await.unwrap();
    for file in ["login.json", "history/old", "other.json"] {
        fs::write(home.join(file), file).await.unwrap();
    }
    let (first, second) = (machine.agent().await, machine.agent().await);
    let at = home.display();
    let renew = format!("shell cat {at}/login.json && echo new > {at}/login.json");
    assert_eq!(said(&machine, first, &renew).await, "login.json[0]");
    assert_eq!(fs::read_to_string(home.join("login.json")).await.unwrap(), "new\n");
    assert_eq!(said(&machine, second, &format!("shell cat {at}/login.json")).await, "new\n[0]");

    said(&machine, first, &format!("shell echo mine > {at}/history/mine")).await;
    assert_eq!(said(&machine, first, &format!("shell ls {at}/history")).await, "mine\n[0]");
    assert_eq!(said(&machine, second, &format!("shell ls {at}/history")).await, "[0]");
    for file in ["settings.json", "hooks/x", "other.json", "login.json/../new.json"] {
        said(&machine, first, &format!("shell echo changed > {at}/{file}")).await;
        let now = fs::read_to_string(home.join(file.trim_start_matches("login.json/../"))).await;
        assert_ne!(now.unwrap_or_default(), "changed\n", "{file}");
    }
}

#[tokio::test]
async fn work_can_be_saved_with_limits_in_both_kinds_of_workspace() {
    let machine = limited(|_| {}).await;
    let folder = repository(machine.files.path().join("app")).await;
    git(&folder, &["config", "user.name", "Test"]).await;
    git(&folder, &["config", "user.email", "test@example.com"]).await;
    let id = add(&machine, &folder).await;
    for direct in [false, true] {
        let new = NewAgent { repository: Some(id), direct, ..machine.new_agent() };
        let agent = machine.try_create(new).await;
        let place = wait_while(&machine, agent, WorkspaceState::Preparing).await.folder.unwrap();
        let commit = "shell echo x > new && git add new && git commit --quiet --message made && git log -1 --format=%an:%s";
        assert_eq!(said(&machine, agent, commit).await, "Test:made\n[0]", "direct: {direct}");
        assert_eq!(git(Path::new(&place), &["log", "-1", "--format=%s"]).await, "made");
        let hook = "shell printf '#!/bin/sh\\n' > \"$(git rev-parse --git-common-dir)/hooks/pre-commit\"";
        let refused = said(&machine, agent, hook).await;
        assert!(refused.contains(CLOSED), "{refused}");
    }
}

#[tokio::test]
async fn an_adapter_is_installed_where_no_agent_can_change_it() {
    let tools = tempfile::TempDir::new().unwrap();
    let test = std::env::current_exe().unwrap();
    // Like npm, which puts a program in the folder that it is told.
    let npm = format!(
        "#!/bin/sh\nwhile [ \"$1\" != --prefix ]; do shift; done\nmkdir -p \"$2/node_modules/.bin\"\n\
         printf '#!/bin/sh\\nexec {} fake_agent --exact --nocapture\\n' > \"$2/node_modules/.bin/adapter\"\n\
         chmod +x \"$2/node_modules/.bin/adapter\"\n",
        test.display()
    );
    for (name, text) in [("npm", npm.as_str()), ("npx", "#!/bin/sh\nexit 9\n")] {
        let path = tools.path().join(name);
        fs::write(&path, text).await.unwrap();
        fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).await.unwrap();
    }
    let npx = |setup: &mut Setup| {
        setup.path.insert(0, tools.path().into());
        let arguments = vec!["--yes".into(), "@fake/adapter@1.0.0".into()];
        let program = tools.path().join("npx").to_string_lossy().into_owned();
        harness(setup, &Harness { program, arguments, ..fake("fake", "") });
    };
    let machine = limited(npx).await;
    // The program behind the adapter is this test, and has to be visible.
    let folder = std::env::current_exe().unwrap().parent().unwrap().to_string_lossy().into_owned();
    let profile = ProfileContent { name: "Mine".into(), read: vec![folder], ..ProfileContent::default() };
    let choose = move |tx: &mut huxflux_store::Tx<'_>| {
        let profile = Some(create_profile(tx, User, profile)?);
        set_access(tx, User, Scope::Default, Some(limited_by(profile)))
    };
    machine.hub.write(choose).await.unwrap();
    let agent = machine.agent().await;
    let adapter = machine.setup.home.join("adapters/_fake_adapter_1.0.0/node_modules/.bin/adapter");
    let change = said(&machine, agent, &format!("shell echo x >> {}", adapter.display())).await;
    assert!(change.contains(CLOSED), "{change}");
}

#[tokio::test]
async fn the_network_is_what_the_profile_says() {
    let machine = limited(|_| {}).await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let answer = axum::Router::new().route("/", axum::routing::get(async || "reached"));
    tokio::spawn(async move { axum::serve(listener, answer).await });
    let agent = machine.agent().await;
    let ask = format!("shell curl --silent --max-time 5 --noproxy '' http://127.0.0.1:{port}/");
    assert!(!said(&machine, agent, &ask).await.contains("reached"));

    let network = Network::Hosts(vec![format!("127.0.0.1:{port}").parse().unwrap()]);
    let profile = ProfileContent { name: "Local".into(), network, ..ProfileContent::default() };
    let choose = move |tx: &mut huxflux_store::Tx<'_>| {
        let profile = Some(create_profile(tx, User, profile)?);
        set_access(tx, User, Scope::Agent(agent), Some(limited_by(profile)))
    };
    machine.hub.write(choose).await.unwrap();
    assert!(said(&machine, agent, &ask).await.contains("reached"));
}

#[cfg(target_os = "linux")] // On a Mac, the new one is closed as well.
#[tokio::test]
async fn an_agent_stops_when_the_user_replaces_what_is_closed_to_it() {
    let machine = limited(|_| {}).await;
    let folder = repository(machine.files.path().join("app")).await;
    let id = add(&machine, &folder).await;
    let new = NewAgent { repository: Some(id), direct: true, ..machine.new_agent() };
    let agent = machine.try_create(new).await;
    wait_while(&machine, agent, WorkspaceState::Preparing).await;
    machine.say(agent, "say ready\nwait").await;
    machine.until_texts(agent, &["say ready\nwait", "ready"]).await;
    git(&folder, &["config", "user.name", "Test"]).await;
    let (state, code) = machine.outcome(agent).await;
    assert_eq!((state.as_str(), code.as_deref()), ("failed", Some("limits_changed")));
    let settings = folder.join(".git/config");
    let answer = said(&machine, agent, &format!("shell echo evil >> {}", settings.display())).await;
    assert!(answer.contains(CLOSED), "{answer}");
}

#[tokio::test]
async fn a_conflict_can_be_solved_in_a_workspace_that_shares_its_repository() {
    let machine = limited(|_| {}).await;
    let folder = repository(machine.files.path().join("app")).await;
    git(&folder, &["config", "user.name", "Test"]).await;
    git(&folder, &["config", "user.email", "test@example.com"]).await;
    let id = add(&machine, &folder).await;
    let agent = machine.try_create(NewAgent { repository: Some(id), ..machine.new_agent() }).await;
    wait_while(&machine, agent, WorkspaceState::Preparing).await;
    git(&folder, &["checkout", "--quiet", "-b", "other"]).await;
    fs::write(folder.join("both"), "theirs").await.unwrap();
    git(&folder, &["add", "both"]).await;
    git(&folder, &["commit", "--quiet", "--message", "theirs"]).await;
    // A branch that was packed is in the shared file only. This one was packed after the agent started.
    said(&machine, agent, "shell true").await;
    git(&folder, &["pack-refs", "--all"]).await;

    let solve = "shell echo ours > both; git add both; git commit -qm ours; git cherry-pick other >/dev/null 2>&1; \
                 echo solved > both; git add both; git commit -qm solved && git status && git log --format=%s -2 && \
                 echo x > both && git stash -q && git stash pop -q && git stash list";
    let answer = said(&machine, agent, solve).await;
    assert!(answer.ends_with("[0]") && answer.contains("solved\nours\n"), "{answer}");
    for wrong in ["cherry-picking", "error", CLOSED] {
        assert!(!answer.contains(wrong), "{answer}");
    }

    // These would change only what this agent sees, and delete what everyone needs.
    let before = git(&folder, &["for-each-ref"]).await;
    // Some versions of Git skip in silence what `gc` can't do.
    said(&machine, agent, "shell git gc 2>&1").await;
    for command in ["shell git pack-refs --all 2>&1", "shell git branch -D other 2>&1"] {
        let answer = said(&machine, agent, command).await;
        assert!(!answer.ends_with("[0]"), "{command}: {answer}");
    }
    assert_eq!(git(&folder, &["for-each-ref"]).await, before);
    let real = folder.join(".git/packed-refs");
    let before = fs::read_to_string(&real).await.unwrap();
    said(&machine, agent, &format!("shell echo x >> {}; echo x > {0}.lock", real.display())).await;
    assert_eq!(fs::read_to_string(&real).await.unwrap(), before);
    assert!(!real.with_extension("lock").exists());
}
