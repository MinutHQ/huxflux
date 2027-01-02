use std::path::{Path, PathBuf};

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
        hidden: &[&str],
    ) -> Result<CollectedFiles, Error> {
        let owned = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
        let (paths, hidden) = (owned(paths), owned(hidden));
        let wanted = CollectFiles { workspace: self.workspace, paths, max_files, max_bytes, hidden };
        self.machine.hub.live.ask(self.machine.id, COLLECT_FILES, &wanted, SOON).await
    }

    /// The paths, or the code of the error.
    async fn found(&self, paths: &[&str]) -> Result<Vec<String>, &'static str> {
        let collected = self.collect(paths, 10, 1024 * 1024, &[]).await.map_err(|error| error.code())?;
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
    let collected = place.collect(&paths, 10, 1000, &[]).await.unwrap().files;
    let found: Vec<_> = collected.iter().map(|file| (file.path.as_str(), file.hash)).collect();
    let expected = [("notes.md", "notes"), ("dist/index.html", "page"), ("dist/img/a.png", "a")];
    assert_eq!(found, expected.map(|(path, content)| (path, FileHash::of(content.as_bytes()))));
    for (_, content) in expected {
        let stored = place.machine.hub.files.start_of(FileHash::of(content.as_bytes()), 100).unwrap();
        assert_eq!(stored, content.as_bytes());
    }
}

#[tokio::test]
async fn a_hidden_file_is_refused_unless_the_user_allows_its_name() {
    let place = place(0).await;
    for path in ["a.txt", "dist/.env", ".git2/config", "dist/.well-known/id/.key", "dist/.well-known/a.txt"] {
        place.write(path, path).await;
    }
    let whole = place.folder.join("dist/.env");
    for path in ["dist/.env", "./dist/.env", whole.to_str().unwrap(), ".git2/config", ".git2", ".missing"] {
        assert_eq!(place.found(&["a.txt", path]).await, Err("hidden_file"), "{path}");
    }
    let said = place.collect(&["dist/.env"], 10, 1000, &[]).await.unwrap_err().to_string();
    assert!(
        said.contains("dist/.env was not published") && said.contains("allow .env in the settings"),
        "{said}"
    );

    let allowed = async |path| {
        let found = place.collect(&[path], 10, 1000, &[".well-known"]).await;
        found.map(|found| found.files.into_iter().map(|file| file.path).collect::<Vec<_>>())
    };
    assert_eq!(allowed("dist/.well-known").await.unwrap(), ["dist/.well-known/a.txt"]);
    for path in ["dist/.env", "dist/.well-known/id/.key"] {
        assert_eq!(allowed(path).await.unwrap_err().code(), "hidden_file", "{path}");
    }
    assert_eq!(allowed("dist").await.unwrap_err().code(), "file_missing", "it has to be named");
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
        place.collect(&["many", "many/0.txt"], files, bytes, &[]).await.map_err(|error| error.code())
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
    let (mut fine, mut tries) = (0, 0);
    while tries < 400 || fine == 0 {
        assert!(tries < 100_000, "it should have been there at times");
        tries += 1;
        match place.collect(&["shown/a.txt"], 1, 100, &[]).await {
            Ok(found) => {
                assert_eq!(found.files[0].hash, FileHash::of(b"fine"));
                fine += 1;
            }
            Err(error) => assert_eq!(error.code(), "file_missing"),
        }
    }
    swapping.abort();
}

/// Until the key is gone. The file that may be sent is never touched, only its folder.
#[expect(
    clippy::disallowed_methods,
    reason = "it has a thread of its own, or it is too slow to hit the moment"
)]
fn link_again_and_again(key: &Path, real: &Path, trap: &Path, shown: &Path) {
    use std::fs::{hard_link, remove_file, rename};
    loop {
        rename(trap, shown).unwrap();
        for _ in 0..20 {
            if hard_link(key, shown.join("a.txt")).is_err() {
                return;
            }
            remove_file(shown.join("a.txt")).unwrap();
        }
        rename(shown, trap).unwrap();
        rename(real, shown).unwrap();
        rename(shown, real).unwrap();
    }
}

/// An agent with limits can't make such a link to something that it can't read, as `limits.rs` shows for Linux.
#[tokio::test]
async fn a_hard_link_gives_nothing_away() {
    let place = place(0).await;
    let key = place.machine.files.path().join("key.txt");
    fs::write(&key, "key").await.unwrap();
    place.write("dist/a.txt", "fine").await;
    fs::hard_link(&key, place.folder.join("dist/key.txt")).await.unwrap();
    assert_eq!(place.found(&["dist/key.txt"]).await, Err("linked_file"));
    assert_eq!(place.found(&["dist"]).await, Err("linked_file"), "nothing is left out without a word");
    fs::remove_file(place.folder.join("dist/key.txt")).await.unwrap();

    let [real, trap, shown] = ["dist", "trap", "shown"].map(|name| place.folder.join(name));
    fs::create_dir(&trap).await.unwrap();
    let swapping = std::thread::spawn({
        let key = key.clone();
        move || link_again_and_again(&key, &real, &trap, &shown)
    });
    let (mut fine, mut tries) = (0, 0);
    while tries < 400 || fine == 0 {
        assert!(tries < 100_000, "it should have been there at times");
        tries += 1;
        match place.collect(&["shown/a.txt"], 1, 100, &[]).await {
            Ok(found) => {
                assert_eq!(found.files[0].hash, FileHash::of(b"fine"));
                fine += 1;
            }
            Err(error) => {
                assert!(matches!(error.code(), "file_missing" | "linked_file" | "file_changed"), "{error}");
            }
        }
    }
    fs::remove_file(key).await.unwrap();
    swapping.join().unwrap();
}
