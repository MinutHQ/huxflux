//! The branches that the user can choose from.

use crate::support::{commit_all, downloaded, from, git, place};
use huxflux_git::Git;
use huxflux_testkit::version_control::write;
use huxflux_vcs::{RepositoryLine, VersionControl};

fn names(mut lines: Vec<RepositoryLine>) -> Vec<(String, bool, bool)> {
    lines.sort_by(|a, b| a.name.cmp(&b.name));
    lines.into_iter().map(|line| (line.name, line.is_main, line.only_here)).collect()
}

fn line(name: &str, is_main: bool, only_here: bool) -> (String, bool, bool) {
    (name.into(), is_main, only_here)
}

#[tokio::test]
async fn each_branch_is_there_once_and_work_can_start_from_it() {
    let place = place().await;
    git(&place.repository, &["branch", "fix/login"]).await;
    let copy = downloaded(&place).await;
    git(&copy, &["remote", "add", "upstream", &place.repository.to_string_lossy()]).await;
    Git.fetch(&copy, Some("upstream/main")).await.unwrap();
    git(&copy, &["branch", "own"]).await;
    let lines = Git.lines(&copy).await.unwrap();
    assert!(lines.iter().all(|line| line.changed_at_ms.is_some_and(|at| at > 0)));
    for (number, line) in lines.iter().enumerate() {
        let (workspace, work) = (place.workspace(&format!("w{number}")), format!("work{number}"));
        Git.create_workspace(&workspace, &from(&copy, &work, Some(&line.name))).await.unwrap();
    }
    let expected = [
        line("fix/login", false, false),
        line("main", true, false),
        line("own", false, true),
        line("upstream/fix/login", false, false),
        line("upstream/main", false, false),
    ];
    assert_eq!(names(lines), expected);
}

#[tokio::test]
async fn a_repository_that_is_not_here_can_be_asked() {
    let place = place().await;
    write(&place.repository, "a.txt", "x").await;
    commit_all(&place.repository).await;
    git(&place.repository, &["branch", "fix/login"]).await;
    let (url, anywhere) = (place.repository.to_string_lossy(), place.repository.parent().unwrap());
    let lines = Git.lines_at(&url, anywhere).await.unwrap();
    assert_eq!(names(lines), [line("fix/login", false, false), line("main", true, false)]);
    let gone = Git.lines_at(&format!("{url}-gone"), anywhere).await;
    assert_eq!(gone.unwrap_err().code(), "repository_unreachable");
}
