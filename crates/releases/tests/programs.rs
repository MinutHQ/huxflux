use std::{fs, os::unix::fs::PermissionsExt, path::Path, sync::Mutex};

use huxflux_kernel::Result;
use huxflux_releases::{Channel, Key, Programs, Release, Source, Version};
use huxflux_testkit::{Releases, archive};
use serde_json::json;
use tempfile::TempDir;

const HUX: (&str, &[u8]) = ("hux", b"#!/bin/sh\n");

struct World {
    releases: Releases,
    source: Source,
    programs: Programs,
    home: TempDir,
}

impl World {
    async fn new() -> Self {
        let releases = Releases::start().await;
        let source = Source::new(releases.place.clone(), vec![Key::new(&releases.key()).unwrap()]).unwrap();
        let home = tempfile::tempdir().unwrap();
        Self { releases, source, programs: Programs::new(home.path()), home }
    }

    async fn add(&self, version: &str) -> Result<()> {
        self.releases.publish("stable", version, &[("huxflux", &says(version)), HUX]);
        self.add_newest().await
    }

    async fn add_newest(&self) -> Result<()> {
        self.programs.add(&self.source, &self.newest().await, |_| ()).await
    }

    async fn newest(&self) -> Release {
        self.source.newest(Channel::Stable).await.unwrap().unwrap().0
    }

    /// Nothing of it may be left where it would be used.
    async fn refuses(&self) -> &'static str {
        let error = self.add_newest().await.unwrap_err();
        assert!(!self.home.path().join("programs/versions/1.2.0").exists());
        assert!(!self.home.path().join("programs/unfinished").exists());
        error.code()
    }
}

fn says(version: &str) -> Vec<u8> {
    format!("#!/bin/sh\necho 'huxflux {version}'\n").into_bytes()
}

fn version(text: &str) -> Version {
    text.parse().unwrap()
}

#[tokio::test]
async fn a_version_is_put_next_to_the_others_and_used_when_told() {
    let world = World::new().await;
    assert_eq!(world.programs.current().await, None);
    world.add("1.1.0").await.unwrap();
    world.programs.make_current(&version("1.1.0")).await.unwrap();
    world.add("1.2.0").await.unwrap();
    assert_eq!(world.programs.current().await, Some(version("1.1.0")), "adding alone changes nothing");
    world.programs.make_current(&version("1.2.0")).await.unwrap();
    assert_eq!(world.programs.current().await, Some(version("1.2.0")));
    let through_link = world.programs.link().join("huxflux");
    assert_eq!(fs::read(&through_link).unwrap(), says("1.2.0"));
    assert_eq!(fs::metadata(&through_link).unwrap().permissions().mode() & 0o777, 0o755);
    assert!(world.programs.has(&through_link).await);
    assert!(!world.programs.has(Path::new("/bin/sh")).await);
}

#[tokio::test]
async fn how_far_it_is_is_told_to_the_end() {
    let world = World::new().await;
    world.releases.publish("stable", "1.2.0", &[("huxflux", &says("1.2.0")), HUX]);
    let release = world.newest().await;
    let so_far = Mutex::new(0);
    world.programs.add(&world.source, &release, |size| *so_far.lock().unwrap() = size).await.unwrap();
    let whole = release.programs.values().next().unwrap().size;
    assert_eq!(*so_far.lock().unwrap(), whole);
}

#[tokio::test]
async fn what_arrives_differently_is_not_used() {
    let world = World::new().await;
    let good = archive(&[("huxflux", &says("1.2.0")), HUX]);
    world.releases.announce("stable", &world.releases.describe("stable", "1.2.0", &good));
    let mut other = good.clone();
    *other.last_mut().unwrap() ^= 1;
    world.releases.put("server-stable/huxflux-1.2.0.tar.gz", &other);
    assert_eq!(world.refuses().await, "update_damaged");
    world.releases.put("server-stable/huxflux-1.2.0.tar.gz", &[good.clone(), vec![0]].concat());
    assert_eq!(world.refuses().await, "update_damaged");
    world.releases.put("server-stable/huxflux-1.2.0.tar.gz", &good[..good.len() / 2]);
    assert_eq!(world.refuses().await, "update_damaged");
    world.releases.put("server-stable/huxflux-1.2.0.tar.gz", &good);
    world.add_newest().await.unwrap();
}

#[tokio::test]
async fn a_program_that_does_not_run_here_is_not_used() {
    let world = World::new().await;
    let cases: [&[u8]; 3] = [b"\x7fELF made for another system", &says("1.1.9"), b"#!/bin/sh\nexit 1\n"];
    for program in cases {
        world.releases.publish("stable", "1.2.0", &[("huxflux", program), HUX]);
        assert_eq!(world.refuses().await, "update_does_not_run");
    }
    world.releases.publish("stable", "1.2.0", &[("huxflux", &says("1.2.0"))]);
    assert_eq!(world.refuses().await, "update_unreadable");
}

#[tokio::test]
async fn a_computer_without_an_own_program_is_told_so() {
    let world = World::new().await;
    let mut release = world.releases.describe("stable", "1.2.0", &archive(&[HUX]));
    *release.pointer_mut("/programs").unwrap() = json!({});
    world.releases.announce("stable", &release);
    assert_eq!(world.refuses().await, "no_program");
}

/// The computer can be turned off in the middle.
#[tokio::test]
async fn what_an_interrupted_attempt_left_is_not_in_the_way() {
    let world = World::new().await;
    let left = world.home.path().join("programs/unfinished/version");
    fs::create_dir_all(&left).unwrap();
    fs::write(left.join("huxflux"), "half").unwrap();
    world.add("1.2.0").await.unwrap();
    assert_eq!(fs::read(world.programs.program(&version("1.2.0"))).unwrap(), says("1.2.0"));
}

#[tokio::test]
async fn old_versions_are_cleared_away() {
    let world = World::new().await;
    world.programs.keep_only(&[]).await.unwrap();
    for one in ["1.0.0", "1.1.0", "1.2.0"] {
        world.add(one).await.unwrap();
    }
    world.programs.keep_only(&[version("1.1.0"), version("1.2.0")]).await.unwrap();
    let there = ["1.0.0", "1.1.0", "1.2.0"].map(|one| world.programs.program(&version(one)).exists());
    assert_eq!(there, [false, true, true]);
}

#[tokio::test]
async fn a_damaged_version_is_replaced() {
    let world = World::new().await;
    world.add("1.2.0").await.unwrap();
    fs::write(world.programs.program(&version("1.2.0")), "").unwrap();
    world.add_newest().await.unwrap();
    assert_eq!(fs::read(world.programs.program(&version("1.2.0"))).unwrap(), says("1.2.0"));
}

#[tokio::test]
async fn an_archive_that_is_here_must_be_what_was_released() {
    let world = World::new().await;
    let whole = archive(&[("huxflux", &says("1.2.0")), HUX]);
    world.releases.announce("stable", &world.releases.describe("stable", "1.2.0", &whole));
    let (here, release) = (world.home.path().join("here.tar.gz"), world.newest().await);
    fs::write(&here, archive(&[("huxflux", &says("1.2.0"))])).unwrap();
    let error = world.programs.add_archive(&here, &release).await.unwrap_err();
    assert_eq!(error.code(), "update_damaged");
    fs::write(&here, whole).unwrap();
    world.programs.add_archive(&here, &release).await.unwrap();
    assert_eq!(fs::read(world.programs.program(&version("1.2.0"))).unwrap(), says("1.2.0"));
}
