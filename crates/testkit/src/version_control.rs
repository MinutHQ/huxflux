//! What every system for version control must do. Call `version_control_suite!` in the system's tests.

use std::path::{Path, PathBuf};

use huxflux_kernel::Result;
use huxflux_vcs::{
    Capability, Change, ChangeKind, CurrentLine, Lines, Merge, NewWorkspace, VersionControl, Workspace,
};
use tempfile::TempDir;
use tokio::fs;

pub struct Place<S> {
    pub system: S,
    pub repository: PathBuf,
    top: TempDir,
}

/// Odd, but allowed. Some of them break programs that split on spaces or lines.
const NAMES: [&str; 5] = [":!odd.txt", "src/a b.txt", "-dash.txt", "å \"quote\".txt", "new\nline.txt"];

impl<S: VersionControl> Place<S> {
    /// `save` turns the files in a folder into a repository.
    pub async fn new<F: Future<Output = ()>>(system: S, save: impl FnOnce(PathBuf) -> F) -> Self {
        let top = TempDir::new().unwrap();
        let repository = top.path().canonicalize().unwrap().join("repository");
        write(&repository, "keep.txt", "one\ntwo\n").await;
        write(&repository, "edit.txt", "one\ntwo\nthree\n").await;
        write(&repository, "docs/delete.txt", "gone\n").await;
        save(repository.clone()).await;
        Self { system, repository, top }
    }

    pub fn workspace(&self, name: &str) -> Workspace {
        let place = self.top.path().canonicalize().unwrap().join("workspaces").join(name);
        Workspace { folder: place.join("files"), notes: place.join("notes") }
    }

    pub async fn try_create(&self, name: &str) -> Result<Workspace> {
        let workspace = self.workspace(name);
        let new = NewWorkspace {
            repository: self.repository.clone(),
            line: Some(format!("huxflux/{name}")),
            base: None,
            from: None,
        };
        self.system.create_workspace(&workspace, &new).await?;
        Ok(workspace)
    }

    pub async fn create(&self, name: &str) -> Workspace {
        self.try_create(name).await.unwrap()
    }

    pub async fn changes(&self, workspace: &Workspace) -> Vec<Change> {
        let base = self.system.state(workspace).await.unwrap().base;
        self.system.changes(workspace, &base, None).await.unwrap()
    }
}

pub async fn write(folder: &Path, path: &str, content: impl AsRef<[u8]>) {
    let file = folder.join(path);
    fs::create_dir_all(file.parent().unwrap()).await.unwrap();
    fs::write(file, content).await.unwrap();
}

pub fn change(path: &str, kind: ChangeKind, added: u64, removed: u64) -> Change {
    Change { path: path.into(), kind, lines: Some(Lines { added, removed }) }
}

pub async fn a_new_workspace_has_the_files_and_no_changes<S: VersionControl>(place: Place<S>) {
    let workspace = place.create("a").await;
    assert_eq!(fs::read_to_string(workspace.folder.join("keep.txt")).await.unwrap(), "one\ntwo\n");
    let state = place.system.state(&workspace).await.unwrap();
    assert!(state.clean);
    assert_eq!(state.revision, state.base);
    assert_eq!(place.changes(&workspace).await, []);

    let (line, files) =
        (place.system.current_line(&workspace).await, place.system.line_files(&workspace).await);
    if place.system.can(Capability::Lines) {
        assert_eq!(line.unwrap(), CurrentLine { name: Some("huxflux/a".into()), operation: None });
        assert_ne!(files.unwrap(), [""; 0].map(PathBuf::from));
    } else {
        assert_eq!(line.unwrap_err().code(), "not_supported");
        assert_eq!(files.unwrap_err().code(), "not_supported");
    }
}

pub async fn changes_have_their_kind_and_lines<S: VersionControl>(place: Place<S>) {
    let workspace = place.create("a").await;
    write(&workspace.folder, "edit.txt", "one\n2\nthree\nfour\n").await;
    fs::remove_file(workspace.folder.join("docs/delete.txt")).await.unwrap();
    write(&workspace.folder, "keep.txt", "one\nTWO\n").await;
    write(&workspace.folder, "image.png", b"PNG\0\0").await;
    write(&workspace.folder, "empty.txt", "").await;
    let mut expected = vec![
        change("edit.txt", ChangeKind::Edited, 2, 1),
        change("keep.txt", ChangeKind::Edited, 1, 1),
        change("docs/delete.txt", ChangeKind::Deleted, 0, 1),
        change("empty.txt", ChangeKind::Added, 0, 0),
        Change { path: "image.png".into(), kind: ChangeKind::Added, lines: None },
    ];
    for name in NAMES {
        write(&workspace.folder, name, "x\ny").await;
        expected.push(change(name, ChangeKind::Added, 2, 0));
    }
    expected.sort_by(|a, b| a.path.cmp(&b.path));
    assert_eq!(place.changes(&workspace).await, expected);
    assert!(!place.system.state(&workspace).await.unwrap().clean);
}

pub async fn only_the_paths_asked_for_are_read<S: VersionControl>(place: Place<S>) {
    let workspace = place.create("a").await;
    for name in NAMES.into_iter().chain(["src/b.txt", "src2/c.txt", "edit.txt"]) {
        write(&workspace.folder, name, "x\n").await;
    }
    let base = place.system.state(&workspace).await.unwrap().base;
    let ask = async |paths: &[&str]| {
        let paths: Vec<String> = paths.iter().map(ToString::to_string).collect();
        let found = place.system.changes(&workspace, &base, Some(&paths)).await.unwrap();
        found.into_iter().map(|change| change.path).collect::<Vec<_>>()
    };
    assert_eq!(ask(&["src"]).await, ["src/a b.txt", "src/b.txt"]);
    assert_eq!(ask(&["edit.txt", "keep.txt", "missing.txt"]).await, ["edit.txt"]);
    assert_eq!(ask(&["*.txt"]).await, Vec::<String>::new(), "a name, not a pattern");
    assert_eq!(ask(&[]).await, Vec::<String>::new());
    let mut names = NAMES.to_vec();
    names.sort_unstable();
    assert_eq!(ask(&names).await, names);
}

pub async fn workspaces_do_not_affect_each_other<S: VersionControl>(place: Place<S>) {
    let (a, b) = (place.create("a").await, place.create("b").await);
    write(&a.folder, "edit.txt", "changed").await;
    assert_eq!(place.changes(&a).await.len(), 1);
    assert_eq!(place.changes(&b).await, []);
    let original = fs::read_to_string(place.repository.join("edit.txt")).await.unwrap();
    assert_eq!(original, "one\ntwo\nthree\n");
    place.system.remove_workspace(&a, true).await.unwrap();
    assert!(place.system.state(&b).await.unwrap().clean);
}

pub async fn unsaved_work_is_never_lost_by_accident<S: VersionControl>(place: Place<S>) {
    let workspace = place.create("a").await;
    write(&workspace.folder, "new.txt", "work").await;
    let refused = place.system.remove_workspace(&workspace, false).await;
    assert_eq!(refused.unwrap_err().code(), "unsaved_changes");
    assert!(workspace.folder.join("new.txt").exists());

    place.system.remove_workspace(&workspace, true).await.unwrap();
    assert!(!workspace.folder.exists());
    assert!(!workspace.notes.exists());
    place.system.remove_workspace(&workspace, false).await.unwrap();
    place.create("a").await;
}

pub async fn creating_it_again_changes_nothing<S: VersionControl>(place: Place<S>) {
    let workspace = place.create("a").await;
    write(&workspace.folder, "new.txt", "work").await;
    place.create("a").await;
    assert_eq!(place.changes(&workspace).await, [change("new.txt", ChangeKind::Added, 1, 0)]);
}

/// Showing "no changes" when the files can't be read has misled people before.
pub async fn a_missing_workspace_is_an_error<S: VersionControl>(place: Place<S>) {
    let workspace = place.create("a").await;
    let base = place.system.state(&workspace).await.unwrap().base;
    fs::remove_dir_all(&workspace.folder).await.unwrap();
    assert_eq!(place.system.state(&workspace).await.unwrap_err().code(), "workspace_missing");
    let changes = place.system.changes(&workspace, &base, None).await;
    assert_eq!(changes.unwrap_err().code(), "workspace_missing");
    if place.system.can(Capability::Lines) {
        assert_eq!(place.system.current_line(&workspace).await.unwrap_err().code(), "workspace_missing");
        let files = place.system.line_files(&workspace).await.unwrap();
        assert_ne!(files, [""; 0].map(PathBuf::from), "to see that it is back");
    }
    place.system.remove_workspace(&workspace, false).await.unwrap();
    place.create("a").await;
}

pub async fn a_missing_repository_is_an_error<S: VersionControl>(place: Place<S>) {
    assert!(place.system.detect(&place.repository).await.unwrap());
    fs::remove_dir_all(&place.repository).await.unwrap();
    assert!(!place.system.detect(&place.repository).await.unwrap());
    let missing = place.try_create("a").await;
    assert_eq!(missing.unwrap_err().code(), "repository_missing");
}

pub async fn the_users_own_folder_can_be_used_and_is_never_deleted<S: VersionControl>(place: Place<S>) {
    let mut workspace = place.workspace("a");
    workspace.folder.clone_from(&place.repository);
    place.system.use_folder(&workspace, None).await.unwrap();
    assert_eq!(place.changes(&workspace).await, []);
    write(&workspace.folder, "new.txt", "work").await;
    place.system.use_folder(&workspace, None).await.unwrap();
    let added = [change("new.txt", ChangeKind::Added, 1, 0)];
    assert_eq!(place.changes(&workspace).await, added);

    for discard_changes in [false, true] {
        place.system.remove_workspace(&workspace, discard_changes).await.unwrap();
        assert!(!workspace.notes.exists());
        assert_eq!(fs::read_to_string(workspace.folder.join("new.txt")).await.unwrap(), "work");
        place.system.use_folder(&workspace, None).await.unwrap();
    }
    place.system.remove_workspace(&workspace, true).await.unwrap();
    fs::remove_dir_all(&workspace.folder).await.unwrap();
    let missing = place.system.use_folder(&workspace, None).await;
    assert_eq!(missing.unwrap_err().code(), "repository_missing");
}

pub async fn a_folder_that_is_already_there_is_never_replaced<S: VersionControl>(place: Place<S>) {
    let workspace = place.workspace("a");
    write(&workspace.folder, "mine.txt", "x").await;
    assert_eq!(place.try_create("a").await.unwrap_err().code(), "folder_exists");
    place.system.remove_workspace(&workspace, true).await.unwrap();
    assert!(workspace.folder.join("mine.txt").exists());
}

pub async fn a_folder_with_changes_is_never_ignored<S: VersionControl>(place: Place<S>) {
    let workspace = place.create("a").await;
    write(&workspace.folder, "src/deep/new.txt", "x").await;
    let folders = ["docs", "src", "src/deep"].map(ToOwned::to_owned);
    assert_eq!(place.system.ignored(&workspace, &folders).await.unwrap(), [""; 0]);
    for file in place.system.change_files(&workspace).await.unwrap() {
        assert!(file.is_absolute(), "{}", file.display());
    }
}

pub async fn every_file_has_a_name_to_look_for<S: VersionControl>(place: Place<S>) {
    let workspace = place.create("one").await;
    for name in NAMES {
        write(&workspace.folder, name, "new").await;
    }
    let mut found = place.system.files(&workspace, 100).await.unwrap();
    found.sort();
    let mut expected: Vec<&str> =
        ["keep.txt", "edit.txt", "docs/delete.txt"].into_iter().chain(NAMES).collect();
    expected.sort_unstable();
    assert_eq!(found, expected);
    assert_eq!(place.system.files(&workspace, 2).await.unwrap().len(), 2);
}

pub async fn committing_saves_everything_once<S: VersionControl>(place: Place<S>) {
    let workspace = place.create("one").await;
    write(&workspace.folder, "edit.txt", "new\n").await;
    fs::remove_file(workspace.folder.join("docs/delete.txt")).await.unwrap();
    for name in NAMES {
        write(&workspace.folder, name, "new").await;
    }
    let before = place.changes(&workspace).await;
    let committed = place.system.commit(&workspace, "Everything").await;
    if !place.system.can(Capability::Commit) {
        assert_eq!(committed.unwrap_err().code(), "not_supported");
        return;
    }
    let state = place.system.state(&workspace).await.unwrap();
    assert_eq!((state.revision, state.clean), (committed.unwrap(), true));
    assert_eq!(place.changes(&workspace).await, before);
    let again = place.system.commit(&workspace, "Nothing").await;
    assert_eq!(again.unwrap_err().code(), "nothing_to_commit");
}

pub async fn merging_says_if_it_can_not_be_done<S: VersionControl>(place: Place<S>) {
    let workspace = place.create("a").await;
    let merge = Merge { revision: None, into: "nothing".into(), start: None, message: "Merge".into() };
    let expected = if place.system.can(Capability::Merge) { "line_missing" } else { "not_supported" };
    assert_eq!(place.system.merge(&workspace, &merge).await.unwrap_err().code(), expected);
}

pub async fn a_line_gets_a_better_name_that_nobody_has<S: VersionControl>(place: Place<S>) {
    let (a, b) = (place.create("a").await, place.create("b").await);
    if !place.system.can(Capability::Lines) {
        assert_eq!(place.system.rename_line(&a, "x").await.unwrap_err().code(), "not_supported");
        return;
    }
    let name = |line: &str| Some(line.to_owned());
    assert_eq!(place.system.free_line(&place.repository, "new").await.unwrap(), "new");
    assert_eq!(place.system.rename_line(&a, "new").await.unwrap(), name("new"));
    assert_eq!(place.system.free_line(&place.repository, "new").await.unwrap(), "new-2");
    assert_eq!(place.system.rename_line(&b, "new").await.unwrap(), name("new-2"));
    assert_eq!(place.system.rename_line(&b, "new-2").await.unwrap(), name("new-2"), "it has that already");
    assert_eq!(place.system.current_line(&b).await.unwrap().name, name("new-2"));
    assert_eq!(place.changes(&b).await, []);
}

pub async fn files_go_back_to_a_kept_moment_and_forward_again<S: VersionControl>(place: Place<S>) {
    let workspace = place.create("a").await;
    let folder = &workspace.folder;
    if !place.system.can(Capability::Save) {
        assert_eq!(place.system.save(&workspace, "one").await.unwrap_err().code(), "not_supported");
        assert_eq!(place.system.restore(&workspace, "one", "x").await.unwrap_err().code(), "not_supported");
        return;
    }
    write(folder, "edit.txt", "first\n").await;
    for name in NAMES {
        write(folder, name, "first\n").await;
    }
    let first = place.changes(&workspace).await;
    place.system.save(&workspace, "one").await.unwrap();
    assert_eq!(place.changes(&workspace).await, first, "keeping a copy changes nothing");

    // At once, so the time of the files doesn't tell that they changed.
    write(folder, "edit.txt", "other\n").await;
    write(folder, "later/new.txt", "later\n").await;
    fs::remove_file(folder.join(NAMES[1])).await.unwrap();
    fs::remove_file(folder.join("keep.txt")).await.unwrap();
    let second = place.changes(&workspace).await;
    place.system.save(&workspace, "one").await.unwrap();

    place.system.restore(&workspace, "one", "two").await.unwrap();
    assert_eq!(place.changes(&workspace).await, first);
    assert_eq!(fs::read_to_string(folder.join("edit.txt")).await.unwrap(), "first\n");
    place.system.restore(&workspace, "two", "three").await.unwrap();
    assert_eq!(place.changes(&workspace).await, second);
    assert_eq!(fs::read_to_string(folder.join("edit.txt")).await.unwrap(), "other\n");
    let missing = place.system.restore(&workspace, "never", "four").await;
    assert_eq!(missing.unwrap_err().code(), "saved_files_missing");
    place.system.remove_workspace(&workspace, true).await.unwrap();
    assert!(!workspace.notes.exists());
}

pub async fn a_copy_starts_the_same_and_goes_its_own_way<S: VersionControl>(place: Place<S>) {
    let (from, to) = (place.create("a").await, place.workspace("b"));
    let copy = async |saved: &str| place.system.copy_workspace(&from, saved, &to, Some("huxflux/a")).await;
    if !place.system.can(Capability::Save) {
        assert_eq!(copy("one").await.unwrap_err().code(), "not_supported");
        return;
    }
    for name in NAMES {
        write(&from.folder, name, "first\n").await;
    }
    write(&from.folder, "edit.txt", "first\n").await;
    fs::remove_file(from.folder.join("keep.txt")).await.unwrap();
    let first = place.changes(&from).await;
    place.system.save(&from, "one").await.unwrap();
    write(&from.folder, "edit.txt", "later\n").await;
    let later = place.changes(&from).await;

    assert_eq!(copy("never").await.unwrap_err().code(), "saved_files_missing");
    assert!(!to.folder.exists());
    copy("one").await.unwrap();
    assert_eq!(place.changes(&to).await, first);
    if place.system.can(Capability::Lines) {
        let line = place.system.current_line(&to).await.unwrap().name;
        assert_eq!(line.as_deref(), Some("huxflux/a-2"));
    }
    write(&to.folder, "edit.txt", "mine\n").await;
    copy("one").await.unwrap();
    assert_eq!(fs::read_to_string(to.folder.join("edit.txt")).await.unwrap(), "mine\n", "it was ready");
    assert_eq!(place.changes(&from).await, later);

    place.system.remove_workspace(&from, true).await.unwrap();
    place.system.save(&to, "own").await.unwrap();
    write(&to.folder, NAMES[1], "changed\n").await;
    place.system.restore(&to, "own", "x").await.unwrap();
    assert_eq!(
        fs::read_to_string(to.folder.join(NAMES[1])).await.unwrap(),
        "first\n",
        "it needs only itself"
    );
}

/// Takes a function that makes a `Place`.
#[macro_export]
macro_rules! version_control_suite {
    ($place:path) => {
        $crate::version_control_suite!($place:
            a_new_workspace_has_the_files_and_no_changes,
            changes_have_their_kind_and_lines,
            only_the_paths_asked_for_are_read,
            workspaces_do_not_affect_each_other,
            unsaved_work_is_never_lost_by_accident,
            creating_it_again_changes_nothing,
            a_missing_workspace_is_an_error,
            a_missing_repository_is_an_error,
            the_users_own_folder_can_be_used_and_is_never_deleted,
            a_folder_that_is_already_there_is_never_replaced,
            a_folder_with_changes_is_never_ignored,
            every_file_has_a_name_to_look_for,
            committing_saves_everything_once,
            merging_says_if_it_can_not_be_done,
            a_line_gets_a_better_name_that_nobody_has,
            files_go_back_to_a_kept_moment_and_forward_again,
            a_copy_starts_the_same_and_goes_its_own_way,
        );
    };
    ($place:path: $($name:ident,)*) => {
        $(#[tokio::test]
        async fn $name() {
            $crate::version_control::$name($place().await).await;
        })*
    };
}
