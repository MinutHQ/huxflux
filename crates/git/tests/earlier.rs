use crate::support::{commit_all, from, git, head, place};
use huxflux_git::Git;
use huxflux_testkit::version_control::{change, write};
use huxflux_vcs::{ChangeKind, NewWorkspace, VersionControl, Workspace};

#[tokio::test]
async fn work_goes_on_from_an_earlier_line_and_leaves_it_alone() {
    let place = place().await;
    git(&place.repository, &["switch", "--quiet", "--create", "old"]).await;
    write(&place.repository, "old.txt", "x\n").await;
    let old = commit_all(&place.repository).await;
    git(&place.repository, &["switch", "--quiet", "main"]).await;

    // The second time, what the work was meant for is gone.
    for (name, base) in [("a", Some("main")), ("b", Some("gone"))] {
        let new = NewWorkspace { from: Some("old".into()), ..from(&place.repository, name, base) };
        let workspace = place.workspace(name);
        Git.create_workspace(&workspace, &new).await.unwrap();
        assert_eq!(head(&workspace).await, old);
        assert_eq!(git(&workspace.folder, &["branch", "--show-current"]).await, name);
        assert_eq!(place.changes(&workspace).await, [change("old.txt", ChangeKind::Added, 1, 0)], "{name}");
        write(&workspace.folder, "more.txt", "x\n").await;
        commit_all(&workspace.folder).await;
        Git.remove_workspace(&workspace, true).await.unwrap();
    }
    assert_eq!(git(&place.repository, &["rev-parse", "old"]).await, old);

    let new = NewWorkspace { from: Some("gone".into()), ..from(&place.repository, "c", Some("main")) };
    let workspace = place.workspace("c");
    Git.create_workspace(&workspace, &new).await.unwrap();
    assert_eq!(place.changes(&workspace).await, [], "without that line, it starts from the base");
}

#[tokio::test]
async fn a_folder_that_is_used_shows_the_work_since_its_base() {
    let place = place().await;
    let folder = place.repository.with_file_name("tree");
    git(&place.repository, &["worktree", "add", "--quiet", "-b", "old", folder.to_str().unwrap()]).await;
    write(&folder, "old.txt", "x\n").await;
    commit_all(&folder).await;
    let added = [change("old.txt", ChangeKind::Added, 1, 0)];
    for (name, base, expected) in [("a", "main", &added[..]), ("b", "gone", &[])] {
        let workspace = Workspace { folder: folder.clone(), notes: place.workspace(name).notes };
        Git.use_folder(&workspace, Some(base)).await.unwrap();
        assert_eq!(place.changes(&workspace).await, expected, "{base}");
        Git.remove_workspace(&workspace, true).await.unwrap();
        assert!(folder.join("old.txt").exists());
    }
}
