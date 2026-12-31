use crate::support::{commit_all, downloaded, from, git, head, line, place};
use huxflux_git::Git;
use huxflux_testkit::{
    version_control::{change, write},
    version_control_suite,
};
use huxflux_vcs::{ChangeKind, PlainFolder, Systems, VersionControl, Workspace};
use std::{collections::BTreeSet, time::Duration};
use tokio::{fs, process::Command, time::sleep};

version_control_suite!(place);

#[tokio::test]
async fn a_rebase_keeps_its_branch() {
    let place = place().await;
    let workspace = place.create("a").await;
    write(&workspace.folder, "edit.txt", "mine\n").await;
    commit_all(&workspace.folder).await;
    write(&place.repository, "edit.txt", "theirs\n").await;
    commit_all(&place.repository).await;
    let (name, rebase) = (Some("huxflux/a".to_owned()), Some("rebase".to_owned()));
    for way in ["--merge", "--apply"] {
        let who = ["-c", "user.name=Test", "-c", "user.email=test@example.com"];
        let start = [&who[..], &["rebase", way, "main"]].concat();
        let output = Command::new("git").current_dir(&workspace.folder).args(start).output().await.unwrap();
        assert!(!output.status.success(), "it stops at the conflict");
        assert_eq!(git(&workspace.folder, &["branch", "--show-current"]).await, "");
        assert_eq!(line(&workspace).await, (name.clone(), rebase.clone()), "{way}");
        git(&workspace.folder, &["rebase", "--abort"]).await;
        assert_eq!(line(&workspace).await, (name.clone(), None), "{way}");
    }
}

#[tokio::test]
async fn commits_count_as_changes_until_they_are_in_the_base() {
    let place = place().await;
    let workspace = place.create("a").await;
    write(&workspace.folder, "new.txt", "x\n").await;
    let saved = commit_all(&workspace.folder).await;
    let state = Git.state(&workspace).await.unwrap();
    assert!(state.clean);
    assert_eq!(state.revision.0, saved);
    let added = [change("new.txt", ChangeKind::Added, 1, 0)];
    assert_eq!(place.changes(&workspace).await, added);

    // The base branch moves on, and the work is updated with it.
    write(&place.repository, "theirs.txt", "y\n").await;
    let theirs = commit_all(&place.repository).await;
    assert_eq!(place.changes(&workspace).await, added);
    let who = ["-c", "user.name=Test", "-c", "user.email=test@example.com"];
    git(&workspace.folder, &[&who[..], &["merge", "--quiet", "--no-edit", "main"]].concat()).await;
    assert_eq!(Git.state(&workspace).await.unwrap().base.0, theirs);
    assert_eq!(place.changes(&workspace).await, added);
}

#[tokio::test]
async fn renames_conflicts_and_ignored_files() {
    let place = place().await;
    let workspace = place.create("a").await;
    let folder = &workspace.folder;
    write(folder, ".gitignore", "out/\n").await;
    write(folder, "out/result", "x").await;
    git(folder, &["mv", "keep.txt", "kept.txt"]).await;
    git(folder, &["rm", "--quiet", "--cached", "docs/delete.txt"]).await;
    let changes = place.changes(&workspace).await;
    let kinds: Vec<_> = changes.iter().map(|change| (change.path.as_str(), &change.kind)).collect();
    let renamed = ChangeKind::Renamed { from: "keep.txt".into() };
    let edited = &ChangeKind::Edited;
    let expected = [(".gitignore", &ChangeKind::Added), ("docs/delete.txt", edited), ("kept.txt", &renamed)];
    assert_eq!(kinds, expected);

    write(folder, "edit.txt", "mine\n").await;
    commit_all(folder).await;
    write(&place.repository, "edit.txt", "theirs\n").await;
    commit_all(&place.repository).await;
    let merge = ["-c", "user.name=Test", "-c", "user.email=test@example.com", "merge", "main"];
    let merge = Command::new("git").current_dir(folder).args(merge).output().await.unwrap();
    assert!(!merge.status.success());
    let changes = place.changes(&workspace).await;
    let conflicts = changes.iter().filter(|change| change.kind == ChangeKind::Conflicted);
    assert_eq!(conflicts.map(|change| change.path.as_str()).collect::<Vec<_>>(), ["edit.txt"]);
}

#[tokio::test]
async fn in_the_users_folder_everything_since_the_start_is_shown() {
    let place = place().await;
    write(&place.repository, "edit.txt", "the user was busy\n").await;
    let workspace = Workspace { folder: place.repository.clone(), notes: place.workspace("a").notes };
    Git.use_folder(&workspace, None).await.unwrap();
    let edited = change("edit.txt", ChangeKind::Edited, 1, 3);
    assert_eq!(place.changes(&workspace).await, std::slice::from_ref(&edited));
    write(&workspace.folder, "new.txt", "x\n").await;
    commit_all(&workspace.folder).await;
    assert_eq!(place.changes(&workspace).await, [edited, change("new.txt", ChangeKind::Added, 1, 0)]);
    let state = Git.state(&workspace).await.unwrap();
    assert!(state.clean);
    assert_eq!(line(&workspace).await, (Some("main".into()), None));
    Git.remove_workspace(&workspace, true).await.unwrap();
    assert_eq!(git(&workspace.folder, &["branch", "--show-current"]).await, "main");
}

#[tokio::test]
async fn very_many_paths_can_be_asked_for() {
    let place = place().await;
    let workspace = place.create("a").await;
    write(&workspace.folder, "n-1.txt", "x").await;
    write(&workspace.folder, "other.txt", "x").await;
    let base = Git.state(&workspace).await.unwrap().base;
    let paths: Vec<String> = (0..50_000).map(|n| format!("n-{n}.txt")).collect();
    let found = Git.changes(&workspace, &base, Some(&paths)).await.unwrap();
    assert_eq!(found, [change("n-1.txt", ChangeKind::Added, 1, 0)]);
}

#[tokio::test]
async fn a_branch_is_kept_only_if_it_has_commits() {
    let place = place().await;
    let (unused, used) = (place.create("unused").await, place.create("used").await);
    write(&used.folder, "new.txt", "x").await;
    let saved = commit_all(&used.folder).await;
    for workspace in [unused, used] {
        Git.remove_workspace(&workspace, false).await.unwrap();
    }
    let branches = git(&place.repository, &["for-each-ref", "--format=%(refname:short)", "refs/heads"]).await;
    assert_eq!(branches, "huxflux/used\nmain");
    assert_eq!(git(&place.repository, &["rev-parse", "huxflux/used"]).await, saved);
}

#[tokio::test]
async fn commits_that_no_branch_has_are_unsaved_work() {
    let place = place().await;
    let workspace = place.create("a").await;
    git(&workspace.folder, &["checkout", "--quiet", "--detach"]).await;
    commit_all(&workspace.folder).await;
    assert_eq!(line(&workspace).await, (None, None));
    let refused = Git.remove_workspace(&workspace, false).await;
    assert_eq!(refused.unwrap_err().code(), "unsaved_changes");
}

#[tokio::test]
async fn an_existing_branch_is_never_taken_over() {
    let place = place().await;
    git(&place.repository, &["branch", "huxflux/a"]).await;
    let refused = place.try_create("a").await;
    assert_eq!(refused.unwrap_err().code(), "line_exists");
    assert_eq!(Git.free_line(&place.repository, "huxflux/a").await.unwrap(), "huxflux/a-2");
    // Cleaning up after the refusal must not remove it either.
    Git.remove_workspace(&place.workspace("a"), true).await.unwrap();
    git(&place.repository, &["rev-parse", "huxflux/a"]).await;
    for line in ["-b", "a..b", "a b", ""] {
        let new = from(&place.repository, line, None);
        let refused = Git.create_workspace(&place.workspace("b"), &new).await;
        assert_eq!(refused.unwrap_err().code(), "invalid_line", "{line}");
    }
}

#[tokio::test]
async fn an_interrupted_creation_is_finished_the_next_time() {
    let place = place().await;
    let workspace = place.create("a").await;
    let notes = workspace.notes.join("git.json");
    let interrupted = fs::read_to_string(&notes).await.unwrap().replace("\"ready\":true", "\"ready\":false");
    fs::write(&notes, &interrupted).await.unwrap();
    fs::remove_file(workspace.folder.join("keep.txt")).await.unwrap();
    fs::remove_file(workspace.folder.join(".git")).await.unwrap();
    place.create("a").await;
    assert_eq!(place.changes(&workspace).await, []);

    // Interrupted before Git had done anything.
    Git.remove_workspace(&workspace, false).await.unwrap();
    write(&workspace.notes, "git.json", &interrupted).await;
    place.create("a").await;
    assert_eq!(place.changes(&workspace).await, []);
}

#[tokio::test]
async fn many_workspaces_can_be_created_at_once() {
    let place = place().await;
    let names: Vec<String> = (0..12).map(|n| format!("w{n}")).collect();
    let (a, b) = names.split_at(6);
    let create = async |names: &[String]| {
        for name in names {
            place.create(name).await;
        }
    };
    let (c, d) = a.split_at(3);
    tokio::join!(create(c), create(d), create(b));
    for name in &names {
        assert_eq!(place.changes(&place.workspace(name)).await, [], "{name}");
    }
}

/// An agent can use Git at any moment, so this can't be prevented.
#[tokio::test]
async fn another_program_that_adds_a_workspace_at_the_same_moment_does_no_harm() {
    let place = place().await;
    place.create("theirs").await;
    let half_done = place.repository.join(".git/worktrees/files/commondir");
    let content = fs::read(&half_done).await.unwrap();
    for name in ["a", "b"] {
        fs::write(&half_done, "").await.unwrap();
        let finish = async {
            sleep(Duration::from_millis(150)).await;
            fs::write(&half_done, &content).await.unwrap();
        };
        tokio::join!(place.create(name), finish);
        assert_eq!(place.changes(&place.workspace(name)).await, []);
    }
    fs::write(&half_done, "").await.unwrap();
    let crashed = Git.create_workspace(&place.workspace("c"), &from(&place.repository, "c", None)).await;
    assert_eq!(crashed.unwrap_err().code(), "git_failed");
}

#[tokio::test]
async fn work_starts_from_the_newest_version_of_the_base() {
    let place = place().await;
    let copy = downloaded(&place).await;
    write(&place.repository, "theirs.txt", "x").await;
    let theirs = commit_all(&place.repository).await;
    Git.fetch(&copy).await.unwrap();
    let a = place.workspace("a");
    Git.create_workspace(&a, &from(&copy, "a", None)).await.unwrap();
    assert_eq!(head(&a).await, theirs, "not the local branch, which is older");

    git(&copy, &["reset", "--quiet", "--hard", "origin/main"]).await;
    let ours = commit_all(&copy).await;
    let b = place.workspace("b");
    Git.create_workspace(&b, &from(&copy, "b", Some("main"))).await.unwrap();
    assert_eq!(head(&b).await, ours, "local commits are included");

    let c = place.workspace("c");
    Git.create_workspace(&c, &from(&copy, "c", Some(&theirs))).await.unwrap();
    assert_eq!(head(&c).await, theirs);
    let missing = Git.create_workspace(&place.workspace("d"), &from(&copy, "d", Some("nope"))).await;
    assert_eq!(missing.unwrap_err().code(), "base_missing");
}

#[tokio::test]
async fn a_repository_that_cannot_be_reached_leaves_nothing_behind() {
    let place = place().await;
    let copy = place.repository.with_file_name("copy");
    let missing = Git.download("/nowhere/at/all", &copy).await;
    assert_eq!(missing.unwrap_err().code(), "repository_unreachable");
    let mut left = fs::read_dir(copy.parent().unwrap()).await.unwrap();
    assert_eq!(left.next_entry().await.unwrap().unwrap().file_name(), "repository");
    assert!(left.next_entry().await.unwrap().is_none());

    // The runner crashed during an earlier attempt.
    write(&copy.with_file_name("copy.unfinished"), "half", "x").await;
    let copy = downloaded(&place).await;
    assert!(!copy.with_file_name("copy.unfinished").exists());
    assert!(!copy.join("half").exists());
    fs::rename(&place.repository, place.repository.with_file_name("moved")).await.unwrap();
    assert_eq!(Git.fetch(&copy).await.unwrap_err().code(), "repository_unreachable");
    Git.create_workspace(&place.workspace("a"), &from(&copy, "a", None)).await.unwrap();
}

#[tokio::test]
async fn a_repository_without_commits_has_nothing_to_start_from() {
    let place = place().await;
    let empty = place.repository.with_file_name("empty");
    fs::create_dir(&empty).await.unwrap();
    git(&empty, &["init", "--quiet"]).await;
    Git.fetch(&empty).await.unwrap();
    let refused = Git.create_workspace(&place.workspace("a"), &from(&empty, "a", None)).await;
    assert_eq!(refused.unwrap_err().code(), "base_missing");
}

/// The folder above is a repository too, and Git would happily use that one.
#[tokio::test]
async fn it_never_answers_about_another_repository() {
    let place = place().await;
    let folder = place.repository.join("inside");
    let workspace = Workspace { folder: folder.clone(), notes: place.workspace("a").notes };
    Git.create_workspace(&workspace, &from(&place.repository, "a", None)).await.unwrap();
    fs::remove_file(folder.join(".git")).await.unwrap();
    assert_eq!(Git.state(&workspace).await.unwrap_err().code(), "workspace_missing");
    assert!(!Git.detect(&place.repository.join("docs")).await.unwrap());
}

#[tokio::test]
async fn the_right_system_is_found_for_a_folder() {
    let place = place().await;
    let systems = Systems::new(vec![std::sync::Arc::new(Git), std::sync::Arc::new(PlainFolder)]);
    for (folder, name) in [(place.repository.clone(), "git"), (place.repository.join("docs"), "folder")] {
        assert_eq!(systems.detect(&folder).await.unwrap().describe().name, name);
        assert_eq!(systems.named(name).unwrap().describe().name, name);
    }
    let missing = systems.detect(&place.repository.join("nope")).await;
    assert_eq!(missing.err().unwrap().code(), "repository_missing");
    assert_eq!(systems.named("svn").err().unwrap().code(), "unknown_version_control");
}

#[tokio::test]
async fn folders_are_ignored_exactly_where_git_status_says_so() {
    let place = place().await;
    let workspace = place.create("a").await;
    let folder = &workspace.folder;
    write(folder, ".gitignore", "[ab]*/\nout/*\n!out/kept/\nmodule/\nold/\nplanned/\nå/\n").await;
    let tracked = ["abc/x", "old/deep/x", "docs/a/deep/x"];
    let new =
        ["a*/x", "ab/x", "out/kept/x", "out/new/deep/x", "old/new/x", "planned/x", "docs/a/new/x", "å/x"];
    for path in tracked.iter().chain(&new) {
        write(folder, path, "x").await;
    }
    git(folder, &["add", "--force", "abc/x", "old/deep/x", "docs/a/deep/x"]).await;
    git(folder, &["add", "--force", "--intent-to-add", "planned/x"]).await;
    git(folder, &["init", "--quiet", "module"]).await;
    commit_all(&folder.join("module")).await;
    git(folder, &["add", "--force", "module"]).await;

    let status = ["-c", "core.quotePath=false", "status", "--porcelain", "--untracked-files=all"];
    let output = git(folder, &[&status[..], &["--ignored=matching"]].concat()).await;
    let marked: Vec<&str> = output.lines().filter_map(|line| line.strip_prefix("!! ")).collect();
    let folders: BTreeSet<String> = tracked
        .iter()
        .chain(&new)
        .chain(&["module/x"])
        .flat_map(|path| {
            path.match_indices('/').filter_map(|(end, _)| path.get(..end)).map(ToOwned::to_owned)
        })
        .collect();
    let expected: Vec<&String> = folders
        .iter()
        .filter(|folder| marked.iter().any(|marked| format!("{folder}/").starts_with(marked)))
        .collect();
    assert_eq!(expected, ["a*", "ab", "docs/a/new", "old/new", "out/new", "out/new/deep", "å"]);

    let asked: Vec<String> = folders.iter().cloned().collect();
    let mut found = Git.ignored(&workspace, &asked).await.unwrap();
    found.sort_unstable();
    assert_eq!(found.iter().collect::<Vec<_>>(), expected);
}

#[tokio::test]
async fn only_folders_without_tracked_files_are_ignored() {
    let place = place().await;
    let workspace = place.create("a").await;
    let folder = &workspace.folder;
    let ask = async |folders: &[&str]| {
        let folders: Vec<String> = folders.iter().map(ToString::to_string).collect();
        Git.ignored(&workspace, &folders).await.unwrap()
    };
    write(folder, ".gitignore", "build/\nmodules/\n*.log\n:!odd/\n").await;
    for path in ["build/kept", "build/cache/x", "modules/a/x", "logs/x.log", "nested/deep/x", ":!odd/x"] {
        write(folder, path, "x").await;
    }
    git(folder, &["add", "--force", "build/kept"]).await;
    git(&folder.join("nested"), &["init", "--quiet"]).await;
    commit_all(&folder.join("nested")).await;
    git(folder, &["add", "nested"]).await;
    let all = ["build", "build/cache", "modules", "modules/a", "logs", "docs", "nested", "nested/deep"];
    let mut names = Git.files(&workspace, 100).await.unwrap();
    names.retain(|name| !["keep.txt", "edit.txt", "docs/delete.txt"].contains(&name.as_str()));
    names.sort_unstable();
    assert_eq!(names, [".gitignore", "build/kept", "nested"], "one that is ignored but kept counts");
    let mut found = ask(&all).await;
    found.sort_unstable();
    assert_eq!(found, ["build/cache", "modules", "modules/a", "nested/deep"]);
    assert_eq!(ask(&["logs", ":!fine", "*"]).await, [""; 0]);
    assert_eq!(ask(&["docs", ":!odd"]).await, [":!odd"]);
    assert_eq!(ask(&[".git", "docs/.git/x"]).await, [".git", "docs/.git/x"]);
}

/// Every one of these can change the list without a change to a file in the workspace.
#[tokio::test]
async fn the_files_that_decide_what_changed_are_known() {
    let place = place().await;
    let workspace = place.create("a").await;
    let folder = &workspace.folder;
    let content = async || {
        let mut all = Vec::new();
        for file in Git.change_files(&workspace).await.unwrap() {
            all.push(fs::read(file).await.unwrap_or_default());
        }
        all
    };
    write(folder, "new.txt", "x").await;
    let mut before = content().await;
    let mut has_changed = async |what: &str| {
        let now = content().await;
        assert_ne!(before, now, "{what}");
        before = now;
    };
    git(folder, &["add", "new.txt"]).await;
    has_changed("added").await;
    commit_all(folder).await;
    has_changed("committed").await;
    commit_all(&place.repository).await;
    has_changed("the base moved").await;
    git(folder, &["reset", "--quiet", "--soft", "main"]).await;
    has_changed("on another commit").await;
    git(&place.repository, &["pack-refs", "--all"]).await;
    has_changed("packed").await;
}
