use std::{fs, path::Path, sync::Arc};

use huxflux_sdk::{Sdk, open_notification};
use serde_json::json;

use crate::support::{Gate, Network, ScriptedHub, Shown, app, keys, quick, until};

const LIST: &str = "/v1/list";

type Damage = fn(Vec<u8>) -> Vec<u8>;

fn files(folder: &Path) -> Vec<std::path::PathBuf> {
    let mut all = Vec::new();
    for file in fs::read_dir(folder).into_iter().flatten() {
        let path = file.unwrap().path();
        if path.is_dir() { all.extend(files(&path)) } else { all.push(path) }
    }
    all
}

fn is_copy(path: &Path) -> bool {
    path.parent().unwrap().ends_with("copies") && path.extension().is_none()
}

#[tokio::test]
async fn an_app_shows_its_copy_until_the_hub_answers() {
    let (hub, folder, keys) = (ScriptedHub::start().await, tempfile::tempdir().unwrap(), keys());
    let gate = Gate::to(hub.address).await;
    hub.set_list(json!([{ "id": "1", "title": "A walk in the Mountains" }]));
    let (sdk, this) = app(folder.path(), &keys, &gate.url()).await;
    let following = this.follow(LIST.into(), vec!["things".into()]);
    Shown::default().until(&following, |shown| shown.is_fresh).await;
    until("the copy is there", || files(folder.path()).iter().any(|path| is_copy(path))).await;
    drop((following, this, sdk));
    for file in files(folder.path()) {
        let content = fs::read(&file).unwrap();
        assert!(!content.windows(9).any(|part| part == b"Mountains"), "{file:?} can be read");
    }

    // Each of these is how a device or a disk can leave it.
    let damages: [(&str, Damage); 5] = [
        ("as it was", |content| content),
        ("cut off", |content| content[..content.len() / 2].to_vec()),
        ("empty", |_| Vec::new()),
        ("full of zeros", |content| vec![0; content.len()]),
        ("with one wrong bit", |mut content| {
            content[20] ^= 1;
            content
        }),
    ];
    for (name, damage) in damages {
        gate.becomes(Network::Away);
        for path in files(folder.path()).into_iter().filter(|path| is_copy(path)) {
            fs::write(&path, damage(fs::read(&path).unwrap())).unwrap();
        }
        let sdk = Sdk::open_with(folder.path().into(), "phone".into(), Arc::clone(&keys) as _, quick());
        let sdk = sdk.await.unwrap();
        let following = sdk.hubs()[0].follow(LIST.into(), vec!["things".into()]);
        let mut shown = Shown::default();
        if name == "as it was" {
            shown.until(&following, |shown| shown.items.len() == 1).await;
            assert!(!shown.is_fresh);
        }
        gate.becomes(Network::Fine);
        shown.until(&following, |shown| shown.is_fresh && shown.items.len() == 1).await;
        until("there is a new copy", || {
            files(folder.path()).iter().any(|path| is_copy(path) && fs::read(path).unwrap().len() > 40)
        })
        .await;
        drop((following, sdk));
    }
}

/// As when the disk is full: nothing can be written any more.
#[tokio::test]
async fn without_room_on_the_disk_only_the_copy_is_missing() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let (_sdk, this) = app(folder.path(), &keys(), &hub.url()).await;
    let place = folder.path().join("hubs").join(this.id());
    fs::create_dir_all(place.parent().unwrap()).unwrap();
    fs::remove_dir_all(&place).ok();
    fs::write(&place, "no folder").unwrap();
    let (following, mut shown) = (this.follow(LIST.into(), vec!["things".into()]), Shown::default());
    hub.set_list(json!([{ "id": "1" }]));
    shown.until(&following, |shown| shown.items.len() == 1).await;
    let key = this.send("POST".into(), "/v1/do/it".into(), None).await.unwrap();
    assert!(this.outcome(key).await.is_ok());
}

#[tokio::test]
async fn a_removed_hub_leaves_nothing() {
    let (hub, folder, keys) = (ScriptedHub::start().await, tempfile::tempdir().unwrap(), keys());
    let (sdk, this) = app(folder.path(), &keys, &hub.url()).await;
    let following = this.follow(LIST.into(), vec!["things".into()]);
    Shown::default().until(&following, |shown| shown.is_fresh).await;
    let key = this.send("POST".into(), "/v1/do/refused".into(), None).await.unwrap();
    this.outcome(key).await.unwrap_err();
    sdk.remove(this.id()).await.unwrap();
    assert!(sdk.hubs().is_empty());
    assert_eq!(this.send("POST".into(), "/v1/do/it".into(), None).await.unwrap_err().code, "closed");
    drop((following, this, sdk));
    let left: Vec<_> = files(folder.path());
    assert!(left.iter().all(|path| path.ends_with("lock")), "{left:?}");
    assert_eq!(open_notification(&*keys, "AAAA").unwrap_err().code, "unreadable");
}
