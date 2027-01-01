//! What agents with limits share of their harness's folder in the user's home.
#![cfg(unix)]

use std::path::PathBuf;

use huxflux_harness::{Apart, Harness, Needs, OwnFolder};
use tokio::fs;

use crate::{
    limits::{harness, limited, said},
    support::{Machine, fake},
};

/// On a Mac, each keeps its conversations elsewhere in one of these ways.
fn ways() -> [Apart; 2] {
    let apart = |talks: &str| Apart {
        environment: [("TALKS".into(), talks.into()), ("LOGIN".into(), "{user}/.fake".into())].into(),
        ..Apart::default()
    };
    let moved = Apart {
        moved: vec![".fake".into()],
        login: vec![".fake/login.json*".into()],
        ..apart("{own}/.fake/history")
    };
    [moved, apart("{own}/history")]
}

const OLD: &str = "what-the-user-said-before";

async fn with_a_folder(apart: Apart) -> (Machine, PathBuf) {
    let own = OwnFolder {
        changes: vec!["login.json".into()],
        private: vec!["history/".into()],
        protect: vec!["settings.json".into(), "hooks/".into()],
    };
    let needs = Needs { folders: [(".fake".to_owned(), own)].into(), apart: Some(apart), ..Needs::default() };
    let machine = limited(|setup| harness(setup, &Harness { needs: Some(needs), ..fake("fake", "") })).await;
    let home = machine.files.path().join(".fake");
    fs::create_dir_all(home.join("history")).await.unwrap();
    for (file, content) in [("login.json", "login.json"), ("history/old", OLD), ("other.json", "other.json")]
    {
        fs::write(home.join(file), content).await.unwrap();
    }
    (machine, home)
}

#[tokio::test]
async fn the_login_is_shared_and_settings_are_not() {
    for way in ways() {
        let (machine, home) = with_a_folder(way).await;
        let (first, second) = (machine.agent().await, machine.agent().await);
        let at = home.display();
        let renew = format!("shell cat {at}/login.json && echo new > {at}/login.json");
        assert_eq!(said(&machine, first, &renew).await, "login.json[0]");
        assert_eq!(fs::read_to_string(home.join("login.json")).await.unwrap(), "new\n");
        assert_eq!(said(&machine, second, &format!("shell cat {at}/login.json")).await, "new\n[0]");
        for file in ["settings.json", "hooks/x", "other.json", "login.json/../new.json"] {
            said(&machine, first, &format!("shell echo changed > {at}/{file}")).await;
            let now = fs::read_to_string(home.join(file.trim_start_matches("login.json/../"))).await;
            assert_ne!(now.unwrap_or_default(), "changed\n", "{file}");
        }
    }
}

#[tokio::test]
async fn conversations_are_not_shared() {
    for way in ways() {
        let (machine, home) = with_a_folder(way).await;
        let (first, second) = (machine.agent().await, machine.agent().await);
        // Where the harness keeps them: in its usual folder, or where its environment says.
        let talks = format!("shell T=${{TALKS:-{}/history}}; mkdir -p $T; cd $T", home.display());
        said(&machine, first, &format!("{talks}; echo mine > mine")).await;
        assert_eq!(said(&machine, first, &format!("{talks}; ls")).await, "mine\n[0]");
        assert_eq!(said(&machine, second, &format!("{talks}; ls")).await, "[0]");

        let kept = said(&machine, first, &format!("{talks}; pwd -P")).await;
        let kept = kept.lines().next().unwrap();
        if kept.starts_with(machine.setup.home.canonicalize().unwrap().to_str().unwrap()) {
            let other = said(&machine, second, &format!("shell cat {kept}/mine; echo x > {kept}/mine")).await;
            assert!(!other.contains("mine\n"), "{other}");
            assert_eq!(fs::read_to_string(format!("{kept}/mine")).await.unwrap(), "mine\n");
        }
    }
}

#[tokio::test]
async fn earlier_conversations_can_not_be_read_or_changed() {
    for way in ways() {
        let (machine, home) = with_a_folder(way).await;
        let agent = machine.agent().await;
        let at = home.display();
        let attack = format!(
            "shell exec 2>&1; cat {at}/history/* {at}/history/old {at}/../.fake/./history/old {at}/HISTORY/OLD
             ln -s {at}/history link; cat link/old; echo evil > link/old; ln {at}/history/old hard; cat hard
             cp -R {at}/history copy; cat copy/old; mv {at}/history/old moved; cat moved; mv {at}/history gone; cat gone/old
             mv {at} whole; cat whole/history/old; echo evil > {at}/history/old; echo evil >> {at}/HISTORY/old
             chmod 777 {at}/history; rm -rf {at}/history {at}/History/old; echo evil > {at}/history/new; echo end"
        );
        let output = said(&machine, agent, &attack.replace('\n', ";")).await;
        assert!(output.ends_with("end\n[0]") && !output.contains(OLD), "{output}");
        assert_eq!(fs::read_to_string(home.join("history/old")).await.unwrap(), OLD, "{output}");
        assert!(!home.join("history/new").exists(), "{output}");
    }
}

/// It would count for its next turns, such as what it may do without asking.
#[tokio::test]
async fn an_agent_can_not_replace_the_settings_that_it_finds() {
    let [moved, _] = ways();
    let (machine, home) = with_a_folder(moved).await;
    let agent = machine.agent().await;
    let attack = format!(
        "shell exec 2>&1; cd $(dirname ${{TALKS:-{}/history}}); echo evil > new; mv -f new settings.json; \
         echo evil > settings.json; rm -f settings.json SETTINGS.json; ln -sfn /tmp settings.json; rm -rf hooks; \
         mv ../.fake ../old; mkdir -p ../.fake; cat settings.json; echo end",
        home.display()
    );
    for _ in 0..2 {
        let output = said(&machine, agent, &attack).await;
        assert!(output.ends_with("{}\nend\n[0]"), "{output}");
        assert_eq!(fs::read_to_string(home.join("settings.json")).await.unwrap(), "{}\n");
    }
}

#[tokio::test]
async fn a_harness_that_does_not_use_tmpdir_has_a_folder_for_temporary_files_too() {
    let needs = Needs { temporary: vec!["FAKE_TMP".into()], ..Needs::default() };
    let machine = limited(|setup| harness(setup, &Harness { needs: Some(needs), ..fake("fake", "") })).await;
    let agent = machine.agent().await;
    let write = r#"shell mkdir "$FAKE_TMP/a" && echo x > "$FAKE_TMP/a/b" && cat "$TMPDIR/a/b""#;
    assert_eq!(said(&machine, agent, write).await, "x\n[0]");
}
