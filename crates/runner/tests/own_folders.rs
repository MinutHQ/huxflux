//! What agents with limits share of their harness's folder in the user's home.
#![cfg(unix)]

use std::path::PathBuf;

use huxflux_harness::{Harness, Needs, OwnFolder};
use tokio::fs;

use crate::{
    limits::{harness, limited, said},
    support::{Machine, fake},
};

async fn with_a_folder() -> (Machine, PathBuf) {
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
    (machine, home)
}

#[tokio::test]
async fn the_login_is_shared_and_settings_are_not() {
    let (machine, home) = with_a_folder().await;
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

#[tokio::test]
async fn conversations_are_not_shared() {
    let (machine, home) = with_a_folder().await;
    let (first, second) = (machine.agent().await, machine.agent().await);
    let at = home.display();
    said(&machine, first, &format!("shell echo mine > {at}/history/mine")).await;
    assert_eq!(said(&machine, first, &format!("shell ls {at}/history")).await, "mine\n[0]");
    assert_eq!(said(&machine, second, &format!("shell ls {at}/history")).await, "[0]");
}
