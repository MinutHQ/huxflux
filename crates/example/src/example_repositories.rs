//! Small Git repositories for the scripted agents to work in.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

/// Of a commit, which so gets the same hash each time.
const DATE: &str = "2026-03-02T07:00:00+00:00";
/// For Git in this program and in all agents. Settings of the whole computer don't count.
pub(crate) const SURROUNDINGS: [(&str, &str); 3] =
    [("GIT_AUTHOR_DATE", DATE), ("GIT_COMMITTER_DATE", DATE), ("GIT_CONFIG_NOSYSTEM", "1")];

/// Makes one with a few files. Returns its folder.
pub(crate) fn make(folder: &Path, name: &str) -> anyhow::Result<PathBuf> {
    let folder = folder.join("repositories").join(name);
    for (path, content) in files(name) {
        let path = folder.join(path);
        fs::create_dir_all(path.parent().unwrap_or(&folder))?;
        fs::write(path, content)?;
    }
    for arguments in [
        &["init", "--quiet", "--initial-branch", "main"][..],
        &["config", "user.name", "Robin Vale"],
        &["config", "user.email", "robin@lantern.example"],
        &["add", "."],
        &["commit", "--quiet", "--message", "Start"],
    ] {
        run(&folder, arguments)?;
    }
    Ok(folder)
}

pub(crate) fn begin_branch(folder: &Path, name: &str) -> anyhow::Result<()> {
    run(folder, &["checkout", "--quiet", "-b", name])
}

fn run(folder: &Path, arguments: &[&str]) -> anyhow::Result<()> {
    let done = Command::new("git").arg("-C").arg(folder).args(arguments).output()?;
    anyhow::ensure!(done.status.success(), "git: {}", String::from_utf8_lossy(&done.stderr));
    Ok(())
}

fn files(name: &str) -> Vec<(&'static str, String)> {
    let code = |function: &str| {
        let lines = (1..=30).map(|line| format!("    step({line});\n"));
        format!("fn {function}() {{\n{}}}\n", lines.collect::<String>())
    };
    vec![
        ("README.md", format!("# {name}\n\nMade-up code for the example hub.\n")),
        ("src/main.rs", "fn main() {\n    settings();\n    map();\n}\n".into()),
        ("src/settings.rs", code("settings")),
        ("src/map.rs", code("map")),
        ("src/sync.rs", code("sync")),
        ("styles/colors.css", ":root {\n  --background: #ffffff;\n  --text: #1c1917;\n}\n".into()),
    ]
}
