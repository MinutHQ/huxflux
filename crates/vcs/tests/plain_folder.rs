use huxflux_testkit::{
    version_control::{Place, write},
    version_control_suite,
};
use huxflux_vcs::{NewWorkspace, PlainFolder, VersionControl};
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
    let refused = place.system.fetch(&place.repository).await;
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
