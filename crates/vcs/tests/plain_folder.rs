use huxflux_testkit::{
    version_control::{Place, write},
    version_control_suite,
};
use huxflux_vcs::{NewWorkspace, PlainFolder, Unsaved, VersionControl};
use tokio::fs;

async fn place() -> Place<PlainFolder> {
    Place::new(PlainFolder, async |_| {}).await
}

version_control_suite!(place);

#[tokio::test]
async fn an_interrupted_copy_starts_over() {
    let place = place().await;
    let workspace = place.workspace("a");
    write(&workspace.folder, "half.txt", "x").await;
    write(&workspace.notes, "start/half.txt", "x").await;
    write(&workspace.notes, "own", "").await;
    place.create("a").await;
    assert_eq!(place.changes(&workspace).await, []);
    assert!(!workspace.folder.join("half.txt").exists());
}

#[tokio::test]
async fn it_has_only_one_version_to_start_from() {
    let place = place().await;
    let new = NewWorkspace {
        repository: place.repository.clone(),
        line: None,
        base: Some("main".into()),
        from: None,
    };
    let refused = place.system.create_workspace(&place.workspace("a"), &new).await;
    assert_eq!(refused.unwrap_err().code(), "not_supported");
    let refused = place.system.fetch(&place.repository, None).await;
    assert_eq!(refused.unwrap_err().code(), "not_supported");
}

#[cfg(unix)]
#[tokio::test]
async fn links_are_kept_and_not_followed() {
    let place = place().await;
    fs::symlink("/", place.repository.join("root")).await.unwrap();
    let workspace = place.create("a").await;
    assert_eq!(fs::read_link(workspace.folder.join("root")).await.unwrap().to_str(), Some("/"));
    assert_eq!(place.changes(&workspace).await, []);
}

#[cfg(unix)]
#[tokio::test]
async fn unsaved_work_fits_in_a_file() {
    let place = place().await;
    fs::symlink("/usr", place.repository.join("root")).await.unwrap();
    let workspace = place.create("a").await;
    assert_eq!(place.system.unsaved(&workspace).await.unwrap(), Unsaved::default());
    write(&workspace.folder, "deep/new.txt", "1").await;
    let found = place.system.unsaved(&workspace).await.unwrap();
    assert_eq!(found, place.system.unsaved(&workspace).await.unwrap(), "the same work has the same name");
    write(&workspace.folder, "deep/new.txt", "2").await;
    assert_ne!(found, place.system.unsaved(&workspace).await.unwrap());

    let file = place.repository.with_file_name("work.tar.gz");
    assert_eq!(place.system.pack(&workspace, &found, &file).await.unwrap(), "tar.gz");
    let content = fs::read(&file).await.unwrap();
    let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(content.as_slice()));
    let names = archive.entries().unwrap().map(|one| one.unwrap().path().unwrap().display().to_string());
    let names: Vec<_> = names.collect();
    assert!(["deep/new.txt", "root"].iter().all(|name| names.iter().any(|known| known == name)), "{names:?}");

    let (there, new) = (
        place.workspace("there"),
        NewWorkspace { repository: place.repository.clone(), line: None, base: None, from: None },
    );
    let was = place.system.unsaved(&workspace).await.unwrap().now.unwrap();
    let back = async |files: &[std::path::PathBuf]| place.system.bring_back(&there, &new, &was, files).await;
    assert_eq!(back(&[]).await.unwrap_err().code(), "saved_work_missing");
    for _ in 0..2 {
        back(std::slice::from_ref(&file)).await.unwrap();
        assert_eq!(place.changes(&there).await, place.changes(&workspace).await);
        assert_eq!(fs::read_link(there.folder.join("root")).await.unwrap().to_str(), Some("/usr"));
        write(&there.folder, "deep/new.txt", "older").await;
    }
}
