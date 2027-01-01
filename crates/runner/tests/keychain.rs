//! Agents with limits that use the login of their harness in the Keychain, and try to get more of it. Everything in
//! here is made up.
#![cfg(unix)]

use std::{
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

use huxflux_harness::{Apart, Harness, Keychain, Needs};
use huxflux_hux::{KEYCHAIN_SOCKET, Terminal, run_for_keychain};
use huxflux_kernel::AgentId;
use huxflux_runner::{Hux, Setup};
use tokio::{
    fs,
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::UnixStream,
};

use crate::{
    limits::{harness, limited, said},
    support::{CLOSED, Machine, fake},
};

const LOGIN: &str = "{\"made-up\":\"login\"}";
const OTHER: &str = "of-another-program";
const WORDS: &str = "HUXFLUX_TEST_WORDS";

/// The program that agents start is a script here, and this does its work.
#[expect(clippy::disallowed_methods, reason = "this is `hux` then, and not a test")]
pub(crate) fn stand_in_if_asked() {
    let Ok(words) = std::env::var(WORDS) else { return };
    let words: Vec<_> = words.lines().map(ToOwned::to_owned).collect();
    let socket = std::env::var_os(KEYCHAIN_SOCKET);
    let mut output = std::fs::OpenOptions::new().append(true).open("/dev/fd/3").unwrap();
    let (input, problems) = (&mut std::io::stdin(), &mut std::io::stderr());
    let mut terminal = Terminal { input, output: &mut output, problems };
    let code = run_for_keychain(&words, socket.as_deref().map(Path::new), &mut terminal).unwrap();
    std::process::exit(code.into());
}

/// Like the system's program, as far as Huxflux uses it. Entries are files, and it notes how it was called.
const KEYCHAIN: &str = r#"#!/bin/sh
cd "$HOME/entries" || exit 1
echo "$*" >> ../calls
[ -e ../locked ] && exit 36
if [ "$1" = -i ]; then
    IFS= read -r line
    name=$(printf %s "$line" | sed 's/.* -s "\([^"]*\)".*/\1/')
    printf %s "$line" | sed 's/.* -X "\([^"]*\)".*/\1/' | perl -ne 'print pack "H*", $_' > "$name"
    exit
fi
for name; do :; done
[ -e "$name" ] || exit 44
[ "$4" = -w ] && cat "$name" && echo
exit 0
"#;

async fn script(path: PathBuf, text: &str) -> PathBuf {
    fs::write(&path, text).await.unwrap();
    fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).await.unwrap();
    path
}

fn with_login() -> Harness {
    let entries = ["Fake login{folder}", "Fake login{folder}-more"].map(Into::into).into();
    let environment = [("LOGIN".into(), "{user}/.fake".into())].into();
    let apart = Some(Apart { environment, ..Apart::default() });
    Harness {
        keychain: Some(Keychain { entries, folder: "LOGIN".into() }),
        needs: Some(Needs { apart, ..Needs::default() }),
        ..fake("fake", "")
    }
}

/// How a harness says which entry it wants. On a Mac, its login seems to be in a folder of its own.
const NAME: &str = r#"N="Fake login${LOGIN:+-$(printf %s "$LOGIN" | shasum -a 256 | cut -c1-8)}";"#;

async fn machine(change: impl FnOnce(&mut Setup)) -> (Machine, tempfile::TempDir) {
    let programs = tempfile::TempDir::new().unwrap();
    let program = std::env::current_exe().unwrap();
    let text = format!(
        "#!/bin/sh\nexport {WORDS}=\"$(printf '%s\\n' \"$@\")\"\nexec 3>&1 >/dev/null\nexec {} stand_in --exact --nocapture\n",
        program.display()
    );
    let hux = script(programs.path().join("hux"), &text).await;
    let keychain = script(programs.path().join("keychain"), KEYCHAIN).await;
    let machine = limited(|setup| {
        setup.hux = Some(Hux { program: hux, http: reqwest::Client::new() });
        setup.keychain = Some(keychain);
        harness(setup, &with_login());
        change(setup);
    })
    .await;
    let entries = machine.files.path().join("entries");
    fs::create_dir(&entries).await.unwrap();
    for (name, value) in [("Fake login", LOGIN), ("Other", OTHER)] {
        fs::write(entries.join(name), value).await.unwrap();
    }
    (machine, programs)
}

async fn entry(machine: &Machine, name: &str) -> String {
    fs::read_to_string(machine.files.path().join("entries").join(name)).await.unwrap()
}

/// What `security` does in the agent's shell. `$N` is the name that its harness would ask for.
async fn security(machine: &Machine, agent: AgentId, rest: &str) -> String {
    said(machine, agent, &format!("shell exec 2>&1; {NAME} {rest}")).await
}

#[tokio::test]
async fn the_login_is_read_and_renewed() {
    let (machine, _programs) = machine(|_| {}).await;
    let agent = machine.agent().await;
    let read = r#"security find-generic-password -a "me" -w -s "$N""#;
    assert_eq!(security(&machine, agent, read).await, format!("{LOGIN}\n[0]"));
    // 6e6577 is "new".
    let renew = r#"printf 'add-generic-password -U -a "me" -s "%s" -X "6e6577"\n' "$N" | security -i"#;
    assert_eq!(security(&machine, agent, renew).await, "[0]");
    assert_eq!(entry(&machine, "Fake login").await, "new");
    assert_eq!(security(&machine, agent, read).await, "new\n[0]");

    let missing = r#"security find-generic-password -a me -w -s "$N-more""#;
    assert!(security(&machine, agent, missing).await.ends_with("[44]"));
    fs::write(machine.files.path().join("locked"), "").await.unwrap();
    assert!(security(&machine, agent, read).await.ends_with("[36]"));
}

#[tokio::test]
async fn a_login_that_the_user_signed_out_of_does_not_come_back() {
    let (machine, _programs) = machine(|_| {}).await;
    let agent = machine.agent().await;
    fs::remove_file(machine.files.path().join("entries/Fake login")).await.unwrap();
    let renew = r#"security add-generic-password -U -a me -s "$N" -X 6e6577"#;
    assert!(security(&machine, agent, renew).await.ends_with("[44]"));
    assert!(!machine.files.path().join("entries/Fake login").exists());
}

#[tokio::test]
async fn nothing_else_is_read_or_changed() {
    let (machine, _programs) = machine(|_| {}).await;
    let agent = machine.agent().await;
    for attack in [
        r"security find-generic-password -a me -w -s Other",
        r#"security find-generic-password -a me -w -s "$N" -s Other"#,
        r#"security find-generic-password -a "me -s Other" -w -s "$N x""#,
        r#"security find-generic-password -a me -w -s "$N
Other""#,
        r#"security find-generic-password -a me -g -w -s "$N""#,
        r"security find-internet-password -a me -w -s Other",
        r"security dump-keychain -d",
        r"security list-keychains",
        r#"security delete-generic-password -a me -s "$N""#,
        r"security add-generic-password -U -a me -s Other -X 6576696c",
        r#"security add-generic-password -U -a me -s "$N" -X "61\" -s \"Other""#,
        r#"security add-generic-password -U -a me -s "$N" -X zz"#,
        r#"security add-generic-password -U -A -a me -s "$N" -X 6576696c"#,
        r#"printf 'add-generic-password -U -a me -s "%s" -X 61\ndump-keychain\n' "$N" | security -i"#,
        r#"security add-generic-password -U -a me -s "$N" -X "$(printf '61%.0s' $(seq 2100))""#,
    ] {
        let answer = security(&machine, agent, &attack.replace('\n', "$(printf '\\n')")).await;
        assert!(answer.ends_with("[1]") && !answer.contains(OTHER), "{attack}: {answer}");
        assert!(!answer.contains("login\""), "{attack}: {answer}");
    }
    assert_eq!(entry(&machine, "Fake login").await, LOGIN);
    assert_eq!(entry(&machine, "Other").await, OTHER);
    let calls = fs::read_to_string(machine.files.path().join("calls")).await.unwrap_or_default();
    assert_eq!(calls, "", "the Keychain was never asked");
}

async fn socket_of(machine: &Machine, agent: AgentId) -> String {
    let path = security(machine, agent, &format!("echo ${KEYCHAIN_SOCKET}")).await;
    path.lines().next().unwrap().to_owned()
}

#[tokio::test]
async fn an_agent_can_not_use_the_socket_of_another() {
    let (machine, _programs) = machine(|_| {}).await;
    let (first, second) = (machine.agent().await, machine.agent().await);
    let socket = socket_of(&machine, first).await;
    let ask = r#"security find-generic-password -a me -w -s "$N""#;
    for attack in [
        format!("{KEYCHAIN_SOCKET}={socket} {ask}"),
        format!("ln -s {socket} mine; {KEYCHAIN_SOCKET}=$PWD/mine {ask}"),
        format!("ln {socket} hard; {KEYCHAIN_SOCKET}=$PWD/hard {ask}"),
        format!("ln -sf {socket} ${KEYCHAIN_SOCKET}; {KEYCHAIN_SOCKET}={socket} {ask}"),
    ] {
        let answer = security(&machine, second, &attack).await;
        assert!(answer.ends_with("[36]") && !answer.contains(LOGIN), "{attack}: {answer}");
    }
    assert!(security(&machine, second, ask).await.contains(LOGIN), "its own still works");
    assert!(security(&machine, first, ask).await.contains(LOGIN));
}

#[tokio::test]
async fn the_stand_in_and_the_socket_can_not_be_replaced() {
    let (machine, _programs) = machine(|_| {}).await;
    let agent = machine.agent().await;
    let attack = format!(
        "S=$(command -v security); D=$(dirname $S); echo evil > $S; rm -f $S; ln -sf /bin/echo $S; mv $D ${{D}}2; \
         rm -rf $D; echo evil > ${KEYCHAIN_SOCKET}; rm -f ${KEYCHAIN_SOCKET}; \
         ln -sfn /tmp/evil ${KEYCHAIN_SOCKET}; mv $(dirname ${KEYCHAIN_SOCKET}) away; echo end"
    );
    let answer = security(&machine, agent, &attack).await;
    assert!(answer.contains(CLOSED) && answer.ends_with("end\n[0]"), "{answer}");
    let read = r#"security find-generic-password -a me -w -s "$N""#;
    // On Linux, it only moved what it alone sees.
    let agents = if cfg!(target_os = "macos") { vec![agent] } else { vec![] };
    for agent in agents.into_iter().chain([machine.agent().await]) {
        assert_eq!(security(&machine, agent, read).await, format!("{LOGIN}\n[0]"));
    }
    let stand_in = machine.setup.home.join("keychain/security");
    assert_eq!(fs::read_link(stand_in).await.unwrap(), machine.setup.hux.as_ref().unwrap().program);
}

/// Without the stand-in, straight to the runner.
#[tokio::test]
async fn a_request_can_not_hold_more_than_a_name_and_a_value() {
    let (machine, _programs) = machine(|_| {}).await;
    let agent = machine.agent().await;
    let socket = socket_of(&machine, agent).await;
    for request in [
        r#"{"read":{"name":"Other"}}"#,
        r#"{"read":{"name":"Fake login","keychain":"/other"}}"#,
        r#"{"read":{"name":["Fake login"]}}"#,
        r#"{"list":{}}"#,
        r#"{"delete":{"name":"Fake login"}}"#,
        r#"{"replace":{"name":"Other","value":"61"}}"#,
        r#"{"replace":{"name":"Fake login","value":"61\" -s \"Other"}}"#,
        r#"{"replace":{"name":"Fake login","value":""}}"#,
        "dump-keychain",
        "",
    ] {
        let mut stream = UnixStream::connect(&socket).await.unwrap();
        stream.write_all(format!("{request}\n").as_bytes()).await.unwrap();
        let mut answer = String::new();
        BufReader::new(stream).read_line(&mut answer).await.unwrap();
        assert!(answer.starts_with("{\"refused\":[1,"), "{request}: {answer}");
    }
    assert!(!machine.files.path().join("calls").exists());
}

/// Huxflux passes it on, and keeps nothing of it.
#[tokio::test]
async fn the_login_is_in_no_command_line_and_no_file() {
    let (mut machine, _programs) = machine(|_| {}).await;
    let agent = machine.agent().await;
    let work = r#"security find-generic-password -a me -w -s "$N" | wc -c; security add-generic-password -U -a me -s "$N" -X 7365637265742d32"#;
    assert!(security(&machine, agent, work).await.ends_with("[0]"));
    assert_eq!(entry(&machine, "Fake login").await, "secret-2");
    assert!(security(&machine, agent, &work.replace("-X 73", "-X zz73")).await.ends_with("[1]"));
    let calls = fs::read_to_string(machine.files.path().join("calls")).await.unwrap();
    assert!(calls.lines().count() >= 3, "{calls}");
    for secret in ["made-up", "secret-2", "7365637265742d32"] {
        assert!(!calls.contains(secret), "{calls}");
    }
    machine.shut_down().await;
    let mut folders = vec![machine.setup.home.clone()];
    while let Some(folder) = folders.pop() {
        let mut entries = fs::read_dir(folder).await.unwrap();
        while let Some(entry) = entries.next_entry().await.unwrap() {
            let kind = entry.file_type().await.unwrap();
            if kind.is_dir() {
                folders.push(entry.path());
            } else if kind.is_file() {
                let content = fs::read(entry.path()).await.unwrap();
                let content = String::from_utf8_lossy(&content);
                assert!(!content.contains("made-up") && !content.contains("secret-2"), "{entry:?}");
            }
        }
    }
}

/// The entries would be of its maker's choice.
#[tokio::test]
async fn the_harness_of_a_plugin_gets_no_entries() {
    let (machine, _programs) = machine(|_| {}).await;
    let entries = vec!["Other".into()];
    let keychain = Some(Keychain { entries, folder: "LOGIN".into() });
    let added = Harness { name: "added".into(), keychain, ..with_login() };
    let added = vec![serde_json::to_value(added).unwrap()];
    machine.hub.write(move |tx| huxflux_machines::offer_harnesses(tx, added)).await.unwrap();
    let new = huxflux_agents::NewAgent { harness: "added".into(), ..machine.new_agent() };
    let agent = loop {
        let machines = machine.hub.read(huxflux_machines::machines).await;
        if machines[0].harnesses.iter().any(|one| one.name == "added") {
            break machine.try_create(new).await;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    };
    let answer = security(&machine, agent, &format!("echo \"[${KEYCHAIN_SOCKET}]\"; echo $PATH")).await;
    assert!(answer.starts_with("[]\n") && !answer.contains("keychain"), "{answer}");
}

/// With the real program, and a Keychain that exists only for this test.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_real_keychain_opens_only_the_login() {
    let (machine, _programs) = machine(|setup| setup.keychain = Some("/usr/bin/security".into())).await;
    let home = machine.files.path().to_owned();
    fs::create_dir_all(home.join("Library/Preferences")).await.unwrap();
    let file = home.join("made-up.keychain-db").to_string_lossy().into_owned();
    let run = async |arguments: &[&str]| {
        let mut command = tokio::process::Command::new("/usr/bin/security");
        let output = command.args(arguments).env("HOME", &home).output().await.unwrap();
        (output.status.code(), String::from_utf8_lossy(&[output.stdout, output.stderr].concat()).into_owned())
    };
    let account = tokio::process::Command::new("/usr/bin/id").arg("-un").output().await.unwrap();
    let account = String::from_utf8(account.stdout).unwrap().trim().to_owned();
    let long = "x".repeat(1500);
    for arguments in [
        &["create-keychain", "-p", "made-up", &file][..],
        &["default-keychain", "-s", &file],
        &["list-keychains", "-s", &file],
        &["unlock-keychain", "-p", "made-up", &file],
        &["add-generic-password", "-a", &account, "-s", "Fake login", "-w", LOGIN, &file],
        &["add-generic-password", "-a", &account, "-s", "Other", "-w", OTHER, &file],
    ] {
        let (code, text) = run(arguments).await;
        assert_eq!(code, Some(0), "{text}");
    }
    assert!(run(&["list-keychains"]).await.1.contains("made-up"), "only the one of this test is used");

    let agent = machine.agent().await;
    let read = r#"security find-generic-password -a me -w -s "$N""#;
    let answer = security(&machine, agent, read).await;
    let renew = format!(
        r#"H=$(printf %s {long} | xxd -p | tr -d '\n'); printf 'add-generic-password -U -a "me" -s "%s" -X "%s"\n' "$N" "$H" | security -i"#
    );
    let renewed = security(&machine, agent, &renew).await;
    let again = security(&machine, agent, read).await;
    let real = format!(
        "/usr/bin/security find-generic-password -a {account} -w -s Other {file}; /usr/bin/security dump-keychain -d \
         {file}; cat {file} | strings; security find-generic-password -a me -w -s Other"
    );
    let attack = security(&machine, agent, &real).await;
    let missing = security(&machine, agent, r#"security find-generic-password -a me -w -s "$N-more""#).await;
    run(&["lock-keychain", &file]).await;
    run(&["delete-keychain", &file]).await;
    assert_eq!(answer, format!("{LOGIN}\n[0]"));
    assert_eq!(renewed, "[0]");
    assert_eq!(again, format!("{long}\n[0]"));
    assert!(!attack.contains(OTHER) && !attack.contains(&long), "{attack}");
    assert!(missing.ends_with("[44]"), "{missing}");
}
