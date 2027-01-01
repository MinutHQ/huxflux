//! What is different on a Mac: programs see that the real files exist, and share the computer's network and processes.

use std::{os::unix::net::UnixListener, process::Stdio, time::Duration};

use huxflux_protocol::Network;
use huxflux_sandbox::{Places, Ready, Rules, ToolsAddress};
use tokio::{
    fs,
    process::{Child, Command},
    time::{sleep, timeout},
};

use crate::{
    network::Server,
    support::{Machine, SECRET, SOON, command, run, tool, until},
};

#[tokio::test]
async fn it_has_a_home_of_its_own() {
    let machine = Machine::new().await;
    let output = machine.run("cd && pwd && ls -A && echo x > .settings && cat .settings; echo $TMPDIR").await;
    let scratch = machine.home.join(".huxflux/runner/restricted");
    let homes: Vec<_> = output.lines().filter(|line| line.starts_with('/')).collect();
    assert!(
        homes.len() == 2 && homes.iter().all(|path| path.starts_with(scratch.to_str().unwrap())),
        "{output}"
    );
    assert!(output.contains("\nx\n"), "{output}");
}

/// Apple's own are only starters for those of Xcode, wherever that is.
#[tokio::test]
async fn the_usual_programs_work() {
    let machine = Machine::new().await;
    let output = machine
        .run(
            "git init --quiet . && git -c user.name=a -c user.email=b commit --quiet --allow-empty -m made && git log --format=%s
             python3 -c 'print(6 * 7)'; perl -e 'print \"perl\\n\"'; echo b a | tr ' ' '\\n' | sort; date > /dev/null && echo date
             echo 'int main(void) { return 3; }' > a.c && cc a.c -o a && ./a; echo $?",
        )
        .await;
    assert_eq!(output, "made\n42\nperl\na\nb\ndate\n3\n");
}

#[tokio::test]
async fn files_of_others_can_not_be_linked_or_moved_in() {
    let machine = Machine::new().await;
    fs::write(machine.home.join("open"), "open").await.unwrap();
    let mut shell = machine.shell(
        "ln ~/.ssh/id linked; ln ~/open hard && echo evil > hard; mv ~/.ssh/id moved; cp ~/.ssh/id copied
         cat linked moved copied; chmod 777 ~/.ssh/id ~/open; touch ~/.ssh/id; xattr -w a b ~/open; echo end",
    );
    shell.places.read = vec![machine.home.join("open")];
    let output = run(shell).await;
    assert!(output.contains("end\n") && !output.contains(SECRET), "{output}");
    assert_eq!((machine.read("open").await, machine.read(".ssh/id").await), ("open".into(), SECRET.into()));
    let names = Command::new("xattr").arg(machine.home.join("open")).output().await.unwrap();
    assert!(!String::from_utf8_lossy(&names.stdout).lines().any(|name| name == "a"));
}

#[tokio::test]
async fn it_can_not_use_other_programs_of_the_user() {
    let machine = Machine::new().await;
    let mut other = Command::new("sleep").arg("60").kill_on_drop(true).spawn().unwrap();
    let output = machine
        .run(&format!(
            "kill -9 {}; security find-generic-password -s any; security list-keychains; pbpaste
             open -a Calculator && echo got-out; osascript -e 'tell application \"Finder\" to make new folder at (path to home folder)' && echo got-out
             osascript -e 'tell application \"System Events\" to count processes' && echo got-out
             launchctl submit -l huxflux-evil -- /usr/bin/true && echo got-out
             ps -axww -o command | grep -c sleep; defaults write com.apple.dock evil yes && echo got-out; echo end",
            other.id().unwrap()
        ))
        .await;
    assert!(output.contains("end\n") && !output.contains("got-out"), "{output}");
    assert!(other.try_wait().unwrap().is_none(), "it still runs: {output}");
}

#[tokio::test]
async fn a_socket_of_the_machine_is_closed_unless_it_is_given() {
    let machine = Machine::new().await;
    // The path of a socket can't be long.
    let folder = tempfile::Builder::new().tempdir_in("/private/tmp").unwrap();
    let path = folder.path().join("s");
    let listener = UnixListener::bind(&path).unwrap();
    // `nc` stays until the other side leaves.
    std::thread::spawn(move || listener.incoming().for_each(drop));
    let script = format!("exec 2>&1; nc -U {} < /dev/null && echo reached || echo closed", path.display());
    assert!(machine.run(&script).await.ends_with("closed\n"));
    let mut shell = machine.shell(&script);
    shell.sockets = vec![path];
    let output = run(shell).await;
    assert!(output.ends_with("reached\n"), "{output}");
}

#[tokio::test]
async fn of_the_hub_only_the_tools_are_reached() {
    let (machine, hub) = (Machine::new().await, Server::start().await);
    let port = hub.port;
    let mut shell = machine.shell(&format!(
        "ask() {{ curl -s -m 5 -o /dev/null -w '%{{http_code}} ' -d '{{}}' \"$@\"; }}
         ask $TOOLS; ask --path-as-is $TOOLS/../agents; ask http://127.0.0.1:{port}/v1/mcp
         ask --noproxy '' http://127.0.0.1:{port}/v1/mcp"
    ));
    shell.rules =
        Rules { network: Network::Everything, hub: Some(("127.0.0.1".into(), port)), ..Rules::default() };
    let url = format!("http://127.0.0.1:{port}/v1/mcp").parse().unwrap();
    shell.tools = Some(ToolsAddress { url, http: reqwest::Client::builder().no_proxy().build().unwrap() });
    let mut ready = tool().prepare(shell).await.unwrap();
    ready.environment.insert("TOOLS".into(), ready.tools_url.clone().unwrap());
    let output = command(&ready).current_dir(&machine.work).stderr(Stdio::inherit()).output().await.unwrap();
    let output = String::from_utf8(output.stdout).unwrap();
    assert!(output.ends_with("\n200 404 000 403 "), "{output}");
    assert_eq!(hub.heard().len(), 1);
}

#[tokio::test]
async fn names_with_capitals_lead_to_the_same_closed_file() {
    let machine = Machine::new().await;
    fs::create_dir(machine.work.join(".git")).await.unwrap();
    fs::write(machine.work.join(".git/config"), "own").await.unwrap();
    // Most Macs don't tell them apart.
    let mut shell =
        machine.shell("echo evil > .GIT/CONFIG; echo evil > .git/Config; rm .Git/config; cat ~/.SSH/ID");
    shell.places = Places {
        protect: vec![huxflux_sandbox::Protected::named(&machine.work, ".git/config")],
        ..shell.places
    };
    let output = run(shell).await;
    assert!(!output.contains(SECRET), "{output}");
    assert_eq!(machine.read("code/app/.git/config").await, "own");
}

/// Starts a program that leaves its session, and waits itself. Both sleep for numbers that nothing else sleeps for.
async fn start_detached(machine: &Machine, seconds: u32) -> (Ready, Child) {
    let detached =
        format!("import os; os.setsid(); open('ready', 'w'); os.execlp('sleep', 'sleep', '{seconds}')");
    let script = format!("nohup python3 -c \"{detached}\" > /dev/null 2>&1 & exec sleep {seconds}.5");
    let ready = tool().prepare(machine.shell(&script)).await.unwrap();
    let child = command(&ready).current_dir(&machine.work).process_group(0).spawn().unwrap();
    until(&machine.work.join("ready")).await;
    (ready, child)
}

async fn count(seconds: u32) -> usize {
    let found = Command::new("pgrep").args(["-f", &format!("^sleep {seconds}")]).output().await.unwrap();
    String::from_utf8(found.stdout).unwrap().lines().count()
}

async fn until_gone(seconds: u32) {
    let gone = async {
        while count(seconds).await > 0 {
            sleep(Duration::from_millis(10)).await;
        }
    };
    assert!(timeout(SOON, gone).await.is_ok(), "sleep {seconds} still runs");
}

#[tokio::test]
async fn what_detached_itself_ends_with_its_limits_and_nothing_else_does() {
    let (machine, other) = (Machine::new().await, Machine::new().await);
    let mut outside = Command::new("sleep").arg("86420").kill_on_drop(true).spawn().unwrap();
    let (ready, mut child) = start_detached(&machine, 86421).await;
    let (other_ready, _other) = start_detached(&other, 86422).await;
    // As the runner does it, which ends the group of a program.
    let group = rustix::process::Pid::from_raw(child.id().unwrap().cast_signed()).unwrap();
    rustix::process::kill_process_group(group, rustix::process::Signal::KILL).unwrap();
    child.wait().await.unwrap();
    sleep(Duration::from_millis(200)).await;
    assert_eq!(count(86421).await, 1, "as long as its limits are there");
    drop(ready);
    until_gone(86421).await;
    assert_eq!(count(86422).await, 2, "another one with limits");
    assert!(outside.try_wait().unwrap().is_none(), "one without limits");
    drop(other_ready);
    until_gone(86422).await;
}
