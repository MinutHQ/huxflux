use std::path::{Path, PathBuf};

use huxflux_git::Git;
use huxflux_testkit::version_control::Place;
use huxflux_vcs::{NewWorkspace, VersionControl, Workspace};
use tokio::process::Command;

pub(crate) async fn git(folder: &Path, arguments: &[&str]) -> String {
    let output = Command::new("git").current_dir(folder).args(arguments).output().await.unwrap();
    assert!(output.status.success(), "{arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap().trim_end().to_owned()
}

pub(crate) async fn commit_all(folder: &Path) -> String {
    git(folder, &["add", "--all"]).await;
    let who = ["-c", "user.name=Test", "-c", "user.email=test@example.com", "-c", "commit.gpgsign=false"];
    let commit = ["commit", "--quiet", "--allow-empty", "--message", "work"];
    git(folder, &[&who[..], &commit].concat()).await;
    git(folder, &["rev-parse", "HEAD"]).await
}

pub(crate) async fn make(folder: PathBuf) {
    git(&folder, &["init", "--quiet", "--initial-branch=main"]).await;
    for (name, value) in
        [("user.name", "Test"), ("user.email", "test@example.com"), ("commit.gpgsign", "false")]
    {
        git(&folder, &["config", name, value]).await;
    }
    commit_all(&folder).await;
}

pub(crate) async fn place() -> Place<Git> {
    Place::new(Git, make).await
}

pub(crate) fn from(repository: &Path, line: &str, base: Option<&str>) -> NewWorkspace {
    let line = Some(line.to_owned());
    NewWorkspace { repository: repository.to_owned(), line, base: base.map(Into::into), from: None }
}

/// A copy of the repository, as if it had been downloaded.
pub(crate) async fn downloaded(place: &Place<Git>) -> PathBuf {
    let copy = place.repository.with_file_name("copy");
    Git.download(&place.repository.to_string_lossy(), &copy).await.unwrap();
    copy
}

pub(crate) async fn head(workspace: &Workspace) -> String {
    git(&workspace.folder, &["rev-parse", "HEAD"]).await
}

pub(crate) async fn line(workspace: &Workspace) -> (Option<String>, Option<String>) {
    let line = Git.current_line(workspace).await.unwrap();
    (line.name, line.operation)
}
