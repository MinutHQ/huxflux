use std::{fs, time::Duration};

use huxflux_kernel::FileHash;

use crate::support::{Gate, Network, ScriptedHub, app, keys, until};

fn content() -> Vec<u8> {
    (0..1_000_000_u32).flat_map(u32::to_le_bytes).collect()
}

#[tokio::test]
async fn files_arrive_over_a_network_that_breaks() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let gate = Gate::to(hub.address).await;
    let (_sdk, this) = app(folder.path(), &keys(), &gate.url()).await;
    let (content, here) = (content(), folder.path().join("here"));
    let hash = FileHash::of(&content).to_string();
    fs::write(&here, &content).unwrap();
    let upload = this.upload(here);
    for part in 1..6 {
        until("a part arrives", || upload.done() >= part * 500_000).await;
        gate.cut();
    }
    assert_eq!(upload.finish().await.unwrap(), hash);
    assert_eq!((upload.done(), upload.total()), (4_000_000, 4_000_000));
    assert!(hub.now().uploaded == content);

    hub.now().file.clone_from(&content);
    for cut in [0, 1, 300_000, 2_000_000] {
        gate.cut_after(cut);
        let there = folder.path().join(format!("new/{cut}"));
        let download = this.download(&hash, there.clone()).unwrap();
        assert_eq!(download.finish().await.unwrap(), hash);
        assert!(fs::read(there).unwrap() == content);
    }
}

#[tokio::test]
async fn a_download_goes_on_after_the_app_was_killed() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let (_sdk, this) = app(folder.path(), &keys(), &hub.url()).await;
    let (content, there) = (content(), folder.path().join("there"));
    let hash = FileHash::of(&content).to_string();
    hub.now().file.clone_from(&content);
    for (name, before) in [
        ("half of it", content[..1_234_567].to_vec()),
        ("all of it", content.clone()),
        ("something else", vec![7; 100]),
        ("too much", vec![7; 5_000_000]),
    ] {
        fs::write(folder.path().join("there.part"), before).unwrap();
        this.download(&hash, there.clone()).unwrap().finish().await.unwrap();
        assert!(fs::read(&there).unwrap() == content, "{name}");
        assert!(!folder.path().join("there.part").exists());
    }
}

#[tokio::test]
async fn a_file_that_cannot_arrive_is_an_error() {
    let (hub, folder) = (ScriptedHub::start().await, tempfile::tempdir().unwrap());
    let gate = Gate::to(hub.address).await;
    let (_sdk, this) = app(folder.path(), &keys(), &gate.url()).await;
    hub.now().file = b"something else".to_vec();
    let (hash, there) = (FileHash::of(b"what was asked for").to_string(), folder.path().join("there"));
    let wrong = this.download(&hash, there.clone()).unwrap();
    assert_eq!(wrong.finish().await.unwrap_err().code, "unclear_answer");
    assert!(!there.exists());
    assert_eq!(this.download("nonsense", there).err().unwrap().code, "invalid_hash");
    assert_eq!(this.upload("/no/such/file".into()).finish().await.unwrap_err().code, "storage");

    gate.becomes(Network::Away);
    let late = this.upload(folder.path().join("lock"));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(late.done(), 0);
}
