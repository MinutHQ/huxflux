use std::{
    collections::BTreeMap,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
};

use huxflux_docker::{Docker, Exits, Login, Opened, Program};
use huxflux_kernel::{Error, Result, SandboxId, Token};
use huxflux_protocol::Limits;
use huxflux_sandboxes::{Blueprint, Found, SandboxKind};
use tempfile::TempDir;
use tokio::fs;

/// Keeps a list of what runs in a file, and notes how it was called.
const FAKE: &str = r#"#!/bin/sh
cd "$(dirname "$0")"
echo "$*" >> calls
case "$1" in
  run)
    [ -e broken ] && { echo "no such image" >&2; exit 125; }
    for word in "$@"; do case "$word" in --label=dev.huxflux.sandbox=*) echo "${word##*=}" >> running;; esac; done;;
  ps) cat running 2>/dev/null || true;;
  rm) rm -f running;;
  version) [ -e off ] && { echo "no daemon" >&2; exit 1; }; echo linux;;
esac
"#;

struct Counted(Arc<AtomicUsize>);

struct Open(Arc<AtomicUsize>);

impl Drop for Open {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

#[async_trait::async_trait]
impl Exits for Counted {
    async fn open(&self, _: &Blueprint, folder: &Path, _: &str, _: &str, _: &str) -> Result<Opened> {
        if folder.join("fail").exists() {
            return Err(Error::conflict("test", "closed"));
        }
        self.0.fetch_add(1, Ordering::SeqCst);
        let environment = BTreeMap::from([("DOOR".to_owned(), "1".to_owned())]);
        Ok(Opened { environment, keep: Box::new(Open(Arc::clone(&self.0))) })
    }
}

struct World {
    folder: TempDir,
    docker: Docker,
    open: Arc<AtomicUsize>,
    blueprint: Blueprint,
}

impl World {
    async fn new() -> Self {
        let folder = TempDir::new().unwrap();
        let program = folder.path().join("docker");
        fs::write(&program, FAKE).await.unwrap();
        for name in ["huxflux", "hux"] {
            fs::write(folder.path().join(name), "").await.unwrap();
        }
        let may_run = std::os::unix::fs::PermissionsExt::from_mode(0o700);
        fs::set_permissions(&program, may_run).await.unwrap();
        let open = Arc::new(AtomicUsize::new(0));
        let program = Program {
            docker: program,
            folder: folder.path().join("sandboxes"),
            programs: folder.path().into(),
            logins: vec![Login { name: "claude".into(), closed: vec!["plugins".into()] }],
            logins_folder: folder.path().join("logins"),
            user: (1000, 1000),
        };
        let docker = Docker::new(program, Box::new(Counted(Arc::clone(&open))));
        let blueprint = Blueprint {
            id: SandboxId::generate(),
            name: "Box".into(),
            image: "image:1".into(),
            limits: Limits::default(),
            credentials: Vec::new(),
            token: Some(Token::from("s3cret".to_owned())),
            home: None,
            ends_at_ms: None,
        };
        Self { folder, docker, open, blueprint }
    }

    async fn calls(&self) -> Vec<String> {
        let path = self.folder.path().join("calls");
        let calls = fs::read_to_string(&path).await.unwrap_or_default();
        fs::remove_file(path).await.ok();
        calls.lines().map(Into::into).collect()
    }

    fn open(&self) -> usize {
        self.open.load(Ordering::SeqCst)
    }

    fn found(&self, is_running: bool) -> Vec<Found> {
        vec![Found { id: self.blueprint.id, is_running, since_ms: None }]
    }
}

#[tokio::test]
async fn it_is_started_once_and_its_ways_out_are_renewed() {
    let mut world = World::new().await;
    assert_eq!(world.docker.list().await.unwrap(), []);
    world.docker.start(&world.blueprint).await.unwrap();
    let calls = world.calls().await;
    let run = calls.iter().find(|call| call.starts_with("run ")).unwrap();
    assert!(run.contains("--network=none") && run.contains("--env=DOOR=1"), "{run}");
    assert!(calls.iter().all(|call| !call.contains("s3cret")), "everyone can see a command line");
    let token = world.folder.path().join(format!("sandboxes/{}/doors/token", world.blueprint.id));
    assert_eq!(fs::read_to_string(&token).await.unwrap(), "s3cret");

    world.blueprint.token = None;
    world.docker.start(&world.blueprint).await.unwrap();
    assert!(!world.calls().await.iter().any(|call| call.starts_with("run ")));
    assert_eq!(world.open(), 1);
    assert_eq!(world.docker.list().await.unwrap(), world.found(true));
}

#[tokio::test]
async fn nothing_stays_open_when_it_fails_or_stops() {
    let world = World::new().await;
    world.docker.start(&world.blueprint).await.unwrap();
    let doors = world.folder.path().join(format!("sandboxes/{}/doors", world.blueprint.id));
    fs::write(doors.join("fail"), "").await.unwrap();
    assert!(world.docker.start(&world.blueprint).await.is_err());
    assert_eq!(world.open(), 0, "the old limits don't stay");
    fs::remove_file(doors.join("fail")).await.unwrap();

    world.docker.start(&world.blueprint).await.unwrap();
    world.docker.stop(world.blueprint.id).await.unwrap();
    assert_eq!((world.open(), world.docker.list().await.unwrap()), (0, world.found(false)));

    fs::write(world.folder.path().join("broken"), "").await.unwrap();
    let error = world.docker.start(&world.blueprint).await.unwrap_err();
    assert_eq!((error.message(), world.open()), ("Docker said: no such image", 0));

    world.docker.remove(world.blueprint.id).await.unwrap();
    assert!(!doors.exists());
    assert_eq!(world.docker.list().await.unwrap(), []);
}

#[tokio::test]
async fn the_user_is_told_what_is_missing() {
    let world = World::new().await;
    fs::remove_file(world.folder.path().join("hux")).await.unwrap();
    assert!(world.docker.check().await.unwrap_err().contains("`hux` is missing"));
    fs::write(world.folder.path().join("hux"), "").await.unwrap();
    if cfg!(target_os = "linux") {
        world.docker.check().await.unwrap();
        fs::create_dir(world.folder.path().join("sandboxes")).await.unwrap();
        fs::remove_file(world.folder.path().join("docker")).await.unwrap();
        // The hub does this every 30 seconds.
        world.docker.list().await.unwrap_err();
        assert!(world.docker.check().await.unwrap_err().contains("Install Docker"));
    }
}

#[tokio::test]
async fn a_link_that_an_agent_put_into_the_shared_folder_is_not_followed() {
    let world = World::new().await;
    world.docker.start(&world.blueprint).await.unwrap();
    let closed = world.folder.path().join("logins/claude/plugins");
    assert!(closed.is_dir() && world.folder.path().join("logins/.empty").is_dir());
    fs::remove_dir(&closed).await.unwrap();
    fs::symlink("/etc", &closed).await.unwrap();
    let error = world.docker.start(&world.blueprint).await.unwrap_err();
    assert!(error.message().contains("isn't a folder"), "{error}");
    assert_eq!(world.open(), 0);
}

/// Every app that shows the sandboxes asks for it.
#[tokio::test]
async fn it_is_asked_again_only_after_something_went_wrong() {
    let world = World::new().await;
    for _ in 0..3 {
        assert_eq!(world.docker.check().await, Ok(()));
    }
    assert_eq!(world.calls().await.len(), 1);

    fs::write(world.folder.path().join("broken"), "").await.unwrap();
    world.docker.start(&world.blueprint).await.unwrap_err();
    world.calls().await;
    let off = world.folder.path().join("off");
    fs::write(&off, "").await.unwrap();
    for _ in 0..2 {
        assert!(world.docker.check().await.unwrap_err().contains("no daemon"));
    }
    fs::remove_file(off).await.unwrap();
    assert_eq!(world.docker.check().await, Ok(()));
    assert_eq!(world.calls().await.len(), 3, "the user sees at once that it works again");
}
