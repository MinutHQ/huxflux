use std::path::Path;

use huxflux_kernel::{MachineId, Result, WorkspaceId};
use huxflux_protocol::{
    EntryKind, FIND_FILES, FileContent, FindFiles, FolderList, FoundFiles, LIST_FOLDER, READ_FILE, Search,
    Shown, WorkspacePath,
};
use huxflux_workspaces::WorkspaceState;

use tokio::{
    fs::{self, symlink},
    process::Command,
};

use crate::support::{Machine, SOON, git, wait_while, with_repository};

struct Place {
    machine: Machine,
    id: MachineId,
    workspace: WorkspaceId,
    folder: std::path::PathBuf,
}

async fn place() -> Place {
    let (machine, _, repository) = with_repository().await;
    let agent = machine
        .try_create(huxflux_agents::NewAgent { repository: Some(repository), ..machine.new_agent() })
        .await;
    let workspace = wait_while(&machine, agent, WorkspaceState::Preparing).await;
    Place { id: machine.id, machine, workspace: workspace.id, folder: workspace.folder.unwrap().into() }
}

impl Place {
    fn at(&self, path: &str) -> WorkspacePath {
        WorkspacePath { workspace: self.workspace, path: path.into() }
    }

    async fn list(&self, path: &str) -> Result<FolderList> {
        self.machine.hub.live.ask(self.id, LIST_FOLDER, &self.at(path), SOON).await
    }

    async fn read(&self, path: &str) -> Result<FileContent> {
        self.machine.hub.live.ask(self.id, READ_FILE, &self.at(path), SOON).await
    }

    async fn find(&self, text: &str, limit: usize) -> FoundFiles {
        let content = FindFiles {
            workspace: self.workspace,
            search: Search { text: text.into(), limit, folders: false },
        };
        self.machine.hub.live.ask(self.id, FIND_FILES, &content, SOON).await.unwrap()
    }

    async fn write(&self, path: &str, content: impl AsRef<[u8]>) {
        let path = self.folder.join(path);
        fs::create_dir_all(path.parent().unwrap()).await.unwrap();
        fs::write(path, content).await.unwrap();
    }
}

fn code<T>(result: Result<T>) -> &'static str {
    result.err().map_or("worked", |error| error.code())
}

#[tokio::test]
async fn a_folder_is_listed_with_folders_first() {
    let place = place().await;
    place.write("src/deep/x.rs", "x").await;
    place.write("Zoo/x", "").await;
    place.write("B.txt", "12345").await;
    let list = place.list("").await.unwrap();
    let names: Vec<_> = list.entries.iter().map(|entry| (entry.name.as_str(), entry.kind)).collect();
    // Version control's own entry is a file in some workspaces and a folder in others.
    let names: Vec<_> = names.into_iter().filter(|(name, _)| !name.starts_with(".git")).collect();
    assert_eq!(
        names,
        [
            ("src", EntryKind::Folder),
            ("Zoo", EntryKind::Folder),
            ("a.txt", EntryKind::File),
            ("B.txt", EntryKind::File)
        ]
    );
    assert_eq!(list.entries.last().unwrap().size, Some(5));
    assert_eq!(place.list("src").await.unwrap().entries.len(), 1);
    assert_eq!(code(place.list("a.txt").await), "not_a_folder");
    assert_eq!(code(place.list("nothing").await), "file_missing");
}

#[tokio::test]
async fn a_very_full_folder_is_cut_and_says_so() {
    let place = place().await;
    for number in 0..2003 {
        place.write(&format!("many/{number}"), "").await;
    }
    let list = place.list("many").await.unwrap();
    assert_eq!((list.entries.len(), list.left_out), (2000, 3));
}

#[tokio::test]
async fn nothing_outside_the_workspace_can_be_seen() {
    let place = place().await;
    let outside = place.machine.files.path().join("outside");
    fs::create_dir(&outside).await.unwrap();
    fs::write(outside.join("secret"), "secret").await.unwrap();
    symlink(&outside, place.folder.join("way-out")).await.unwrap();
    symlink(outside.join("secret"), place.folder.join("secret")).await.unwrap();
    symlink("../../../outside/secret", place.folder.join("relative")).await.unwrap();
    symlink("way-out", place.folder.join("twice")).await.unwrap();
    symlink("loop", place.folder.join("loop")).await.unwrap();
    symlink("a.txt", place.folder.join("fine")).await.unwrap();
    symlink(place.folder.join("a.txt"), place.folder.join("also-fine")).await.unwrap();
    // Its name starts the same, but it is another folder.
    let next = place.folder.with_file_name(format!("{}-next", place.workspace));
    fs::create_dir(&next).await.unwrap();
    fs::write(next.join("x"), "secret").await.unwrap();
    symlink(&next, place.folder.join("next")).await.unwrap();

    for path in ["way-out", "twice", "next"] {
        assert_eq!(code(place.list(path).await), "outside_workspace", "{path}");
    }
    for path in ["secret", "way-out/secret", "twice/secret", "next/x"] {
        assert_eq!(code(place.read(path).await), "outside_workspace", "{path}");
    }
    let absolute = outside.join("secret").to_string_lossy().into_owned();
    for path in ["../x", "src/../../x", "/etc/passwd", &absolute, "./a.txt", "a\0b"] {
        assert_eq!(code(place.read(path).await), "invalid_path", "{path}");
    }
    assert_eq!(code(place.read("loop").await), "file_missing");
    for path in ["fine", "also-fine"] {
        assert!(matches!(place.read(path).await.unwrap().shown, Shown::Text { .. }), "{path}");
    }

    let list = place.list("").await.unwrap();
    let closed = list.entries.iter().filter(|entry| entry.kind == EntryKind::Closed);
    let closed: Vec<_> = closed.map(|entry| (entry.name.as_str(), entry.link, entry.size)).collect();
    let expected = ["loop", "next", "relative", "secret", "twice", "way-out"].map(|name| (name, true, None));
    assert_eq!(closed, expected);
    let found = place.find("", 200).await.paths;
    assert!(!found.iter().any(|path| expected.iter().any(|(name, ..)| path == name)), "{found:?}");
}

#[tokio::test]
async fn a_file_is_shown_as_what_it_is() {
    let place = place().await;
    let png = [b"\x89PNG\r\n\x1a\n\0\0".as_slice(), &vec![7; 2 * 1024 * 1024]].concat();
    place.write("small.png", &png).await;
    place.write("huge.png", [png.as_slice(), &vec![7; 3 * 1024 * 1024]].concat()).await;
    place.write("program", b"\x7fELF\0\0").await;
    place.write("page.svg", "<svg onload='alert(1)'/>").await;
    place.write("long.txt", "å".repeat(1024 * 1024)).await;
    place.write("empty", "").await;
    let text = |text: &str| Shown::Text { text: text.into(), cut: false };
    assert_eq!(place.read("a.txt").await.unwrap(), FileContent { size: 2, shown: text("a\n") });
    assert_eq!(place.read("empty").await.unwrap().shown, text(""));
    assert_eq!(place.read("program").await.unwrap().shown, Shown::Binary);
    assert_eq!(place.read("huge.png").await.unwrap().shown, Shown::TooLarge);
    assert!(matches!(place.read("page.svg").await.unwrap().shown, Shown::Text { .. }), "it can hold scripts");
    let Shown::Image { media_type, base64 } = place.read("small.png").await.unwrap().shown else { panic!() };
    assert_eq!((media_type.as_str(), base64.len()), ("image/png", png.len().div_ceil(3) * 4));
    let long = place.read("long.txt").await.unwrap();
    assert_eq!(long.size, 2 * 1024 * 1024);
    assert_eq!(long.shown, Shown::Text { text: "å".repeat(512 * 1024), cut: true });

    let made = Command::new("mkfifo").arg(place.folder.join("pipe")).status().await;
    assert!(made.unwrap().success());
    assert_eq!(code(place.read("pipe").await), "not_a_file", "it doesn't wait for somebody to write");
    assert_eq!(code(place.read("").await), "not_a_file");
}

#[tokio::test]
async fn files_are_found_by_name_without_ignored_and_deleted_ones() {
    let place = place().await;
    for path in ["src/user/list.rs", "src/list.rs", "docs/å list.md", "target/list.rs", "tracked.rs"] {
        place.write(path, "x").await;
    }
    place.write(".gitignore", "target/\n").await;
    git(&place.folder, &["add", "tracked.rs"]).await;
    fs::remove_file(place.folder.join("tracked.rs")).await.unwrap();
    let found = place.find("list.rs", 10).await;
    assert_eq!((found.paths, found.complete), (vec!["src/list.rs".into(), "src/user/list.rs".into()], true));
    assert_eq!(place.find("å", 10).await.paths, ["docs/å list.md"]);
    assert_eq!(place.find("tracked", 10).await.paths, Vec::<String>::new());
    let some = place.find("", 2).await;
    assert_eq!((some.paths.len(), some.complete), (2, false));
}

#[tokio::test]
async fn questions_have_an_answer_only_while_the_machine_is_there() {
    let mut place = place().await;
    let unknown = WorkspacePath { workspace: WorkspaceId::generate(), path: String::new() };
    let live = place.machine.hub.live.clone();
    let asked = live.ask::<FolderList>(place.id, LIST_FOLDER, &unknown, SOON).await;
    assert_eq!(code(asked), "workspace_missing");
    fs::rename(&place.folder, Path::new(&place.folder).with_extension("away")).await.unwrap();
    assert_eq!(code(place.list("").await), "workspace_missing");
    let old = live.ask::<()>(place.id, "something_new", &(), SOON).await;
    assert_eq!(code(old), "unknown_question");
    place.machine.cut().await;
    let gone = async {
        while code(place.list("").await) != "machine_not_connected" {
            tokio::task::yield_now().await;
        }
    };
    tokio::time::timeout(SOON, gone).await.unwrap();
    fs::rename(Path::new(&place.folder).with_extension("away"), &place.folder).await.unwrap();
    place.machine.reconnect();
    let back = async {
        while place.list("").await.is_err() {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(SOON, back).await.unwrap();
}
