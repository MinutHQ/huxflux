//! Commits of the user, with real hooks that an agent could have written.

use std::{os::unix::fs::PermissionsExt, path::PathBuf, time::Duration};

use huxflux_agents::NewAgent;
use huxflux_kernel::{Result, WorkspaceId};
use huxflux_protocol::{COMMIT_WORK, CommitWork, CommittedWork, Limits, RunsIn, STOP_CHECKS, WorkspacePlace};
use huxflux_workspaces::WorkspaceState;
use tokio::{fs, time::sleep};

use crate::{
    gates::{until_gone, wait_for},
    limits::limited,
    support::{Machine, SOON, add, git, remove, repository, wait_while, with_repository},
};

struct Work {
    machine: Machine,
    agent: huxflux_kernel::AgentId,
    workspace: WorkspaceId,
    folder: PathBuf,
    repository: PathBuf,
}

impl Work {
    /// With a new file, and hooks in a folder that the agent can change.
    async fn new(machine: Machine, app: PathBuf, id: huxflux_kernel::RepositoryId) -> Self {
        let who = [("user.name", "Me"), ("user.email", "me@example.com"), ("commit.gpgsign", "false")];
        for (name, value) in who.into_iter().chain([("core.hooksPath", "hooks")]) {
            git(&app, &["config", name, value]).await;
        }
        let agent = machine.try_create(NewAgent { repository: Some(id), ..machine.new_agent() }).await;
        let found = wait_while(&machine, agent, WorkspaceState::Preparing).await;
        let folder = PathBuf::from(found.folder.unwrap());
        fs::write(folder.join("new.txt"), "1").await.unwrap();
        Self { machine, agent, workspace: found.id, folder, repository: app }
    }

    async fn unlimited() -> Self {
        let (machine, app, id) = with_repository().await;
        Self::new(machine, app, id).await
    }

    async fn hook(&self, script: &str) {
        fs::create_dir_all(self.folder.join("hooks")).await.unwrap();
        let file = self.folder.join("hooks/pre-commit");
        fs::write(&file, format!("#!/bin/sh\n{script}\n")).await.unwrap();
        fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).await.unwrap();
    }

    async fn commit(&self, limits: Limits, seconds: u32, without_checks: bool) -> Result<CommittedWork> {
        let (workspace, message) = (self.workspace, "Work".into());
        let content = CommitWork { workspace, message, limits, without_checks, seconds };
        self.machine.hub.live.ask(self.machine.id, COMMIT_WORK, &content, SOON).await
    }

    async fn full(&self, seconds: u32, without_checks: bool) -> Result<CommittedWork> {
        self.commit(Limits::full(RunsIn::Machine), seconds, without_checks).await
    }

    async fn stop(&self) {
        let place = WorkspacePlace { workspace: self.workspace };
        self.machine.hub.live.ask::<()>(self.machine.id, STOP_CHECKS, &place, SOON).await.unwrap();
    }

    async fn head(&self) -> String {
        git(&self.folder, &["rev-parse", "HEAD"]).await
    }

    async fn pid(&self) -> String {
        wait_for(self.folder.join("pid")).await;
        // The name is there a moment before its content.
        loop {
            let pid = fs::read_to_string(self.folder.join("pid")).await.unwrap();
            if pid.ends_with('\n') {
                return pid.trim().to_owned();
            }
            sleep(Duration::from_millis(5)).await;
        }
    }
}

#[tokio::test]
async fn failed_checks_say_why_and_the_user_can_commit_without_them() {
    let work = Work::unlimited().await;
    let before = work.head().await;
    work.hook("(seq 1 20000; echo the last words) >&2; exit 1").await;
    let failed = work.full(60, false).await.unwrap_err();
    assert_eq!(failed.code(), "checks_failed");
    let text = failed.to_string();
    assert!(text.ends_with("the last words") && text.len() < 4200, "{} {text}", text.len());
    assert_eq!(work.head().await, before);

    let made = work.full(60, true).await.unwrap();
    assert_eq!((work.head().await, made.commit != before), (made.commit, true));
}

#[tokio::test]
async fn checks_that_pass_can_change_what_is_committed() {
    let work = Work::unlimited().await;
    work.hook("echo better > new.txt; git add new.txt").await;
    let made = work.full(60, false).await.unwrap();
    assert_eq!(git(&work.folder, &["show", &format!("{}:new.txt", made.commit)]).await, "better");
}

/// The agent wrote the hook, and the user presses commit.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn checks_never_have_more_access_than_the_agent() {
    let machine = limited(|_| {}).await;
    let app = repository(machine.files.path().join("app")).await;
    let id = add(&machine, &app).await;
    let work = Work::new(machine, app, id).await;
    let (secret, marker) =
        (work.machine.files.path().join("secret"), work.machine.files.path().join("marker"));
    let script = format!(
        "cat {}; touch {}; echo evil > {}/.git/hooks/post-commit; git config --file {}/.git/config a.b c; echo ran > \
         in.txt; git add in.txt",
        secret.display(),
        marker.display(),
        work.repository.display(),
        work.repository.display(),
    );
    work.hook(&format!("{script}; exit 1")).await;
    let failed = work.commit(Limits::default(), 60, false).await.unwrap_err();
    assert_eq!(failed.code(), "checks_failed");
    assert!(!failed.to_string().contains("the-users-secret"), "{failed}");
    work.hook(&script).await;
    let made = work.commit(Limits::default(), 60, false).await.unwrap();
    assert_eq!(git(&work.folder, &["show", &format!("{}:in.txt", made.commit)]).await, "ran", "it did run");
    assert!(!marker.exists() && !work.repository.join(".git/hooks/post-commit").exists());
    let config = fs::read_to_string(work.repository.join(".git/config")).await.unwrap();
    assert!(!config.contains("[a]"), "{config}");
}

/// Such as hooks for all repositories in the user's home. They are neither left out nor run with more access.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn checks_out_of_reach_and_limits_that_do_not_work_here_stop_the_commit() {
    let machine = limited(|_| {}).await;
    let app = repository(machine.files.path().join("app")).await;
    let id = add(&machine, &app).await;
    let work = Work::new(machine, app, id).await;
    let before = work.head().await;
    work.hook("touch ran").await;
    let sandbox = Limits { runs_in: RunsIn::LocalSandbox, ..Limits::default() };
    assert_eq!(work.commit(sandbox, 60, false).await.unwrap_err().code(), "limits_unavailable");

    let outside = work.machine.files.path().join("hooks");
    fs::rename(work.folder.join("hooks"), &outside).await.unwrap();
    git(&work.repository, &["config", "core.hooksPath", outside.to_str().unwrap()]).await;
    let failed = work.commit(Limits::default(), 60, false).await.unwrap_err();
    assert_eq!(failed.code(), "checks_failed");
    assert!(failed.to_string().contains("can't be opened"), "{failed}");
    assert!(!work.folder.join("ran").exists());
    assert_eq!(work.head().await, before);
}

const SLOW: &str = "sleep 300 & echo $! > pid; echo begun; wait";

#[tokio::test]
async fn slow_checks_end_in_time_with_everything_they_started() {
    let work = Work::unlimited().await;
    work.hook(SLOW).await;
    let late = work.full(1, false).await.unwrap_err();
    assert_eq!(late.code(), "checks_took_too_long");
    assert!(late.to_string().ends_with("begun"), "{late}");
    until_gone(&work.pid().await).await;
}

#[tokio::test]
async fn the_user_stops_checks_and_only_one_commit_runs() {
    let work = Work::unlimited().await;
    let before = work.head().await;
    work.stop().await;
    work.hook(SLOW).await;
    let stop = async {
        let pid = work.pid().await;
        assert_eq!(work.full(60, true).await.unwrap_err().code(), "commit_running");
        work.stop().await;
        pid
    };
    let (stopped, pid) = tokio::join!(work.full(60, false), stop);
    assert_eq!(stopped.unwrap_err().code(), "checks_stopped");
    until_gone(&pid).await;
    assert_eq!(work.head().await, before);
    work.full(60, true).await.unwrap();
}

#[tokio::test]
async fn removing_the_workspace_ends_its_checks() {
    let work = Work::unlimited().await;
    work.hook(SLOW).await;
    let removed = async {
        let pid = work.pid().await;
        assert_eq!(remove(&work.machine, work.agent, true).await.state, WorkspaceState::Removed);
        pid
    };
    let (stopped, pid) = tokio::join!(work.full(60, false), removed);
    assert_eq!(stopped.unwrap_err().code(), "checks_stopped");
    until_gone(&pid).await;
}
