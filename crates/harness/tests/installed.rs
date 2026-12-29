#![cfg(unix)]
#![expect(clippy::unwrap_used, reason = "a failed test should stop here")]

use std::{fs::Permissions, os::unix::fs::PermissionsExt, path::Path};

use huxflux_harness::Harnesses;
use tokio::fs;

async fn install(folder: &Path, program: &str, mode: u32) -> String {
    let path = folder.join(program);
    fs::write(&path, "").await.unwrap();
    fs::set_permissions(&path, Permissions::from_mode(mode)).await.unwrap();
    path.to_str().unwrap().to_owned()
}

#[tokio::test]
async fn only_installed_agents_are_offered() {
    let (first, second) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let folders = [first.path().join("missing"), first.path().into(), second.path().into()];
    let mut harnesses = Harnesses::built_in().unwrap();
    assert_eq!(harnesses.installed(&folders).await.unwrap(), []);

    let npx = install(second.path(), "npx", 0o755).await;
    let claude = install(second.path(), "claude", 0o755).await;
    let agy = install(first.path(), "agy", 0o755).await;
    install(second.path(), "agy", 0o755).await;
    install(first.path(), "codex", 0o644).await;
    fs::create_dir(first.path().join("gemini")).await.unwrap();

    let found = harnesses.installed(&folders).await.unwrap();
    let names: Vec<_> = found.iter().map(|harness| harness.name.as_str()).collect();
    assert_eq!(names, ["antigravity", "claude"]);
    assert_eq!(found[0].program, agy, "the first folder wins");
    assert_eq!(found[1].program, npx);
    assert_eq!(found[1].environment["CLAUDE_CODE_EXECUTABLE"], claude);
    assert!(found[1].environment["PATH"].contains(second.path().to_str().unwrap()));

    let elsewhere = tempfile::tempdir().unwrap();
    let codex = install(elsewhere.path(), "my-codex", 0o755).await;
    harnesses.set_program("codex", Path::new(&codex)).unwrap();
    let found = harnesses.named("codex").unwrap().installed(&folders).await.unwrap().unwrap();
    assert_eq!((found.program, &found.environment["CODEX_PATH"]), (npx, &codex));
    harnesses.set_program("agy", Path::new("/x")).unwrap_err();
}
