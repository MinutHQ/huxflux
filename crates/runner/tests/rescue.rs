//! Work on a machine that is about to be gone.

use std::path::PathBuf;

use huxflux_agents::NewAgent;
use huxflux_files::Who;
use huxflux_kernel::{FileHash, WorkspaceId};
use huxflux_protocol::SavedPlace;
use huxflux_workspaces::{Rescue, SavedCopy, WorkspaceState, work_in};
use tokio::fs;

use crate::{
    files::with_files,
    support::{Machine, add, git, repository, wait_while, workspace_of},
};

struct Place {
    machine: Machine,
    workspace: WorkspaceId,
    folder: PathBuf,
    origin: PathBuf,
    rescue: Rescue,
}

/// With an agent in a repository that has an origin, or in an empty folder.
async fn place(has_repository: bool) -> Place {
    let (machine, _) = with_files("", 0).await;
    let origin = machine.files.path().join("origin");
    let mut new = machine.new_agent();
    if has_repository {
        let folder = repository(machine.files.path().join("app")).await;
        git(&folder, &["clone", "--quiet", "--bare", ".", origin.to_str().unwrap()]).await;
        git(&folder, &["remote", "add", "origin", origin.to_str().unwrap()]).await;
        git(&folder, &["fetch", "--quiet"]).await;
        new = NewAgent { repository: Some(add(&machine, &folder).await), ..new };
    }
    let agent = machine.try_create(new).await;
    wait_while(&machine, agent, WorkspaceState::Preparing).await;
    let known = workspace_of(&machine, agent).await;
    let rescue =
        Rescue { store: machine.hub.store.clone(), live: machine.hub.live.clone(), max_bytes: 100_000 };
    Place { workspace: known.id, folder: known.folder.unwrap().into(), machine, origin, rescue }
}

impl Place {
    async fn has_unsaved(&self) -> Result<bool, String> {
        self.rescue.has_unsaved(self.machine.id).await.map_err(|error| error.to_string())
    }

    async fn can_save(&self) -> Result<(), String> {
        self.rescue.can_save(self.machine.id).await.map_err(|error| error.to_string())
    }

    async fn save(&self) -> Result<(), String> {
        self.rescue.save(self.machine.id).await.map_err(|error| error.to_string())
    }

    async fn saved(&self) -> Vec<SavedCopy> {
        let id = self.workspace;
        self.machine.hub.read(move |connection| work_in(connection, id)).await.saved
    }

    /// The content of a file on the hub, if the user can read it.
    fn file(&self, copy: &SavedCopy) -> (FileHash, String) {
        let SavedPlace::File { hash, name, size } = copy.place.clone() else { panic!("{copy:?}") };
        let files = self.machine.hub.files.clone();
        assert!(files.start_of(hash, 10).is_ok_and(|start| !start.is_empty()) && size > 0);
        (hash, name)
    }
}

#[tokio::test]
async fn it_goes_to_the_code_host_and_the_hub_knows_where() {
    let place = place(true).await;
    assert_eq!(place.has_unsaved().await, Ok(false));
    place.save().await.unwrap();
    assert_eq!(place.saved().await, []);

    fs::write(place.folder.join("new.txt"), "work").await.unwrap();
    assert_eq!(place.has_unsaved().await, Ok(true));
    place.can_save().await.unwrap();
    assert_eq!((place.saved().await, git(&place.origin, &["branch"]).await.lines().count()), (vec![], 1));
    place.save().await.unwrap();
    let saved = place.saved().await;
    let [SavedCopy { place: SavedPlace::Lines { address, lines }, .. }] = &saved[..] else {
        panic!("{saved:?}")
    };
    assert_eq!(address, place.origin.to_str().unwrap());
    assert_eq!(git(&place.origin, &["show", &format!("{}:new.txt", lines[0])]).await, "work");
    assert_eq!(place.has_unsaved().await, Ok(false));
    place.save().await.unwrap();
    assert_eq!(place.saved().await, saved, "it isn't saved twice");
}

#[tokio::test]
async fn what_can_not_be_pushed_comes_to_the_hub_once() {
    let place = place(true).await;
    fs::write(place.folder.join(".env"), "KEY=1").await.unwrap();
    assert_eq!(place.has_unsaved().await, Ok(true));
    place.save().await.unwrap();
    place.save().await.unwrap();
    let saved = place.saved().await;
    assert_eq!(saved.len(), 1, "{saved:?}");
    assert!(place.file(&saved[0]).1.ends_with(".bundle"));
    assert_eq!(git(&place.origin, &["branch"]).await.lines().count(), 1, "others may see that repository");
    git(&place.folder, &["remote", "set-url", "origin", "/nowhere"]).await;
    fs::remove_file(place.folder.join(".env")).await.unwrap();
    fs::write(place.folder.join("more.txt"), "2").await.unwrap();
    place.save().await.unwrap();
    assert_eq!(place.saved().await.len(), 2);
}

#[tokio::test]
async fn work_without_a_repository_comes_as_an_archive() {
    let place = place(false).await;
    assert_eq!(place.has_unsaved().await, Ok(false));
    fs::write(place.folder.join("notes.md"), "work").await.unwrap();
    place.save().await.unwrap();
    let saved = place.saved().await;
    let (hash, name) = place.file(&saved[0]);
    assert!(name.ends_with(".tar.gz"), "{name}");
    let used = move |tx: &mut huxflux_store::Tx<'_>| {
        huxflux_files::use_file(tx, Who::User, hash, &[], "test").map(|file| file.size)
    };
    assert!(place.machine.hub.write(used).await.is_ok(), "the user can download it");
}

#[tokio::test]
async fn what_can_not_be_saved_is_never_called_safe() {
    let mut place = place(true).await;
    git(&place.folder, &["remote", "set-url", "origin", "/nowhere"]).await;
    let noise: Vec<_> =
        (0..40_000_u64).map(|n| format!("{:x}", n.wrapping_mul(0x9e37_79b9_7f4a_7c15))).collect();
    fs::write(place.folder.join("large.txt"), noise.concat()).await.unwrap();
    for failed in [place.can_save().await.unwrap_err(), place.save().await.unwrap_err()] {
        assert!(failed.contains("Git could not push") && failed.contains("at most"), "{failed}");
    }
    fs::remove_file(place.folder.join("large.txt")).await.unwrap();
    fs::create_dir(place.folder.join("nested")).await.unwrap();
    git(&place.folder.join("nested"), &["init", "--quiet"]).await;
    for failed in [place.can_save().await.unwrap_err(), place.save().await.unwrap_err()] {
        assert!(failed.contains("nested/"), "{failed}");
    }
    assert_eq!(place.has_unsaved().await, Ok(true));
    place.machine.cut().await;
    assert!(place.has_unsaved().await.unwrap_err().contains("isn't connected"));
}
