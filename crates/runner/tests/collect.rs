use std::{path::PathBuf, time::Duration};

use huxflux_kernel::{Error, FileHash, WorkspaceId};
use huxflux_protocol::{COLLECT_FILES, CollectFiles, CollectedFiles};
use tokio::{
    fs::{self, symlink},
    process::Command,
    task::JoinHandle,
};

use crate::{
    files::{folder, with_files},
    support::{Machine, SOON, workspace_of},
};

struct Place {
    machine: Machine,
    workspace: WorkspaceId,
    folder: PathBuf,
}

async fn place(lost: usize) -> Place {
    let (machine, _) = with_files("", lost).await;
    let agent = machine.agent().await;
    let folder = folder(&machine, agent).await;
    let workspace = workspace_of(&machine, agent).await.id;
    Place { machine, workspace, folder }
}

impl Place {
    async fn write(&self, path: &str, content: impl AsRef<[u8]>) {
        let path = self.folder.join(path);
        fs::create_dir_all(path.parent().unwrap()).await.unwrap();
        fs::write(path, content).await.unwrap();
    }

    async fn collect(
        &self,
        paths: &[&str],
        max_files: usize,
        max_bytes: u64,
    ) -> Result<CollectedFiles, Error> {
        let paths = paths.iter().map(|path| (*path).to_owned()).collect();
        let wanted = CollectFiles { workspace: self.workspace, paths, max_files, max_bytes };
        self.machine.hub.live.ask(self.machine.id, COLLECT_FILES, &wanted, SOON).await
    }

    /// The paths, or the code of the error.
    async fn found(&self, paths: &[&str]) -> Result<Vec<String>, &'static str> {
        let collected = self.collect(paths, 10, 1024 * 1024).await.map_err(|error| error.code())?;
        Ok(collected.files.into_iter().map(|file| file.path).collect())
    }
}

#[tokio::test]
async fn named_files_and_whole_folders_reach_the_hub() {
    let place = place(1).await;
    place.write("dist/index.html", "page").await;
    place.write("dist/img/a.png", "a").await;
    place.write("dist/.git/config", "key").await;
    place.write("dist/.env", "key").await;
    place.write("notes.md", "notes").await;
    let whole = place.folder.join("dist/index.html");
    let paths = ["notes.md", whole.to_str().unwrap(), "./dist"];
    let collected = place.collect(&paths, 10, 1000).await.unwrap().files;
    let found: Vec<_> = collected.iter().map(|file| (file.path.as_str(), file.hash)).collect();
    let expected = [("notes.md", "notes"), ("dist/index.html", "page"), ("dist/img/a.png", "a")];
    assert_eq!(found, expected.map(|(path, content)| (path, FileHash::of(content.as_bytes()))));
    for (_, content) in expected {
        let stored = place.machine.hub.files.start_of(FileHash::of(content.as_bytes()), 100).unwrap();
        assert_eq!(stored, content.as_bytes());
    }
    assert_eq!(place.found(&["dist/.env"]).await, Ok(vec!["dist/.env".into()]), "it was asked for by name");
}

#[tokio::test]
async fn nothing_outside_of_the_workspace_is_read() {
    let place = place(0).await;
    let outside = place.machine.files.path().join("secrets");
    fs::create_dir_all(&outside).await.unwrap();
    fs::write(outside.join("key.txt"), "key").await.unwrap();
    place.write("a/b.txt", "b").await;
    symlink(outside.join("key.txt"), place.folder.join("a/link.txt")).await.unwrap();
    symlink(&outside, place.folder.join("a/folder")).await.unwrap();
    symlink("b.txt", place.folder.join("a/near.txt")).await.unwrap();
    let pipe = place.folder.join("a/pipe");
    assert!(Command::new("mkfifo").arg(&pipe).status().await.unwrap().success());

    assert_eq!(place.found(&["a"]).await, Ok(vec!["a/b.txt".into()]), "links and pipes are left out");
    let key = outside.join("key.txt");
    for (path, code) in [
        ("a/link.txt", "file_missing"),
        ("a/near.txt", "file_missing"),
        ("a/folder", "file_missing"),
        ("a/folder/key.txt", "file_missing"),
        ("a/pipe", "file_missing"),
        ("a/b.txt/c", "file_missing"),
        ("missing", "file_missing"),
        ("a\0", "file_missing"),
        ("..", "outside_workspace"),
        ("a/../../../secrets/key.txt", "outside_workspace"),
        ("/etc/passwd", "outside_workspace"),
        (key.to_str().unwrap(), "outside_workspace"),
    ] {
        assert_eq!(place.found(&["a/b.txt", path]).await, Err(code), "{path}");
    }
    assert_eq!(place.found(&[]).await, Err("file_missing"));
}

#[tokio::test]
async fn too_much_is_refused_before_anything_is_sent() {
    let place = place(0).await;
    for number in 0..4 {
        place.write(&format!("many/{number}.txt"), "1234").await;
    }
    let collect = async |files, bytes| {
        place.collect(&["many", "many/0.txt"], files, bytes).await.map_err(|error| error.code())
    };
    assert_eq!(collect(4, 16).await.unwrap().files.len(), 4, "each counts once");
    assert_eq!(collect(3, 16).await, Err("too_large"));
    assert_eq!(collect(4, 15).await, Err("too_large"));
    let deep = (0..60).map(|_| "d").collect::<Vec<_>>().join("/");
    place.write(&format!("deep/{deep}/a.txt"), "a").await;
    assert_eq!(place.found(&["deep"]).await, Err("too_large"));
}

/// Swaps a folder for a link to a secret one, again and again, while the runner reads it.
fn swap(place: &Place, outside: PathBuf) -> JoinHandle<()> {
    let (real, link) = (place.folder.join("real"), place.folder.join("link"));
    let shown = place.folder.join("shown");
    tokio::spawn(async move {
        symlink(outside, &link).await.unwrap();
        loop {
            fs::rename(&real, &shown).await.unwrap();
            fs::rename(&shown, &real).await.unwrap();
            fs::rename(&link, &shown).await.unwrap();
            fs::rename(&shown, &link).await.unwrap();
        }
    })
}

#[tokio::test]
async fn a_folder_that_becomes_a_link_at_the_wrong_moment_gives_nothing_away() {
    let place = place(0).await;
    let outside = place.machine.files.path().join("secrets");
    fs::create_dir_all(&outside).await.unwrap();
    fs::write(outside.join("a.txt"), "key").await.unwrap();
    place.write("real/a.txt", "fine").await;
    let swapping = swap(&place, outside);
    let mut fine = 0;
    for _ in 0..400 {
        match place.collect(&["shown/a.txt"], 1, 100).await {
            Ok(found) => {
                assert_eq!(found.files[0].hash, FileHash::of(b"fine"));
                fine += 1;
            }
            Err(error) => assert_eq!(error.code(), "file_missing"),
        }
    }
    swapping.abort();
    tokio::time::sleep(Duration::from_millis(1)).await;
    assert!(fine > 0, "it should have been there at times");
}
