//! Finds the hooks that Git would run before a commit, without running them or anything else of the repository.

use std::path::{Path, PathBuf};

use huxflux_kernel::Result;
use tokio::fs;

use crate::git_command::{INHERITED, LOCAL, ask, git};

const HOOK: &str = "pre-commit";

/// One command for `sh` that fails with the first of them. What it starts can read nothing from outside that it isn't
/// allowed to, so a hook that is out of reach there fails too, instead of being left out.
pub(crate) async fn checks(folder: &Path) -> Result<Option<String>> {
    let mut commands = named(folder).await?;
    let file = hooks_folder(folder).await?.join(HOOK);
    if is_program(&file).await {
        let file = quoted(&file.to_string_lossy());
        commands.push(format!(
            "if ! test -x {file} || ! test -r {file}; then echo {file} \"can't be opened with the access of this worker.\"; exit 1; fi; {file}"
        ));
    }
    if commands.is_empty() {
        return Ok(None);
    }
    // As Git calls them. Nobody is there to type into an editor.
    let begin = format!("unset {}; export GIT_EDITOR=:", INHERITED.join(" "));
    let all = commands.iter().map(|command| format!("(\n{command}\n) || exit 1"));
    Ok(Some([begin].into_iter().chain(all).collect::<Vec<_>>().join("\n")))
}

/// Our own calls turn hooks off, and that setting would be the answer if it weren't left out here.
async fn hooks_folder(folder: &Path) -> Result<PathBuf> {
    let arguments = ["config", "--show-scope", "--type=path", "-z", "--get-all", "core.hooksPath"];
    let set = ask(folder, &arguments, LOCAL).await?.text();
    let parts: Vec<_> = set.split('\0').collect();
    let chosen = parts.as_chunks::<2>().0.iter().rev().find(|[scope, _]| *scope != "command");
    if let Some([_, path]) = chosen {
        return Ok(folder.join(path));
    }
    let shared = ["rev-parse", "--path-format=absolute", "--git-common-dir"];
    Ok(PathBuf::from(git(folder, &shared, LOCAL).await?.text()).join("hooks"))
}

/// Since 2.54, hooks can also be commands in the settings: `hook.<name>.event` and `hook.<name>.command`.
async fn named(folder: &Path) -> Result<Vec<String>> {
    let events = ask(folder, &["config", "-z", "--get-regexp", r"^hook\..*\.event$"], LOCAL).await?.text();
    let mut commands = Vec::new();
    for setting in events.split('\0') {
        let Some((key, HOOK)) = setting.split_once('\n') else { continue };
        let hook = key.trim_end_matches(".event");
        let enabled = ["config", "--type=bool", "--get", &format!("{hook}.enabled")];
        if ask(folder, &enabled, LOCAL).await?.text() == "false" {
            continue;
        }
        let command = ask(folder, &["config", "--get", &format!("{hook}.command")], LOCAL).await?;
        if command.succeeded {
            commands.push(command.text());
        }
    }
    Ok(commands)
}

/// Git leaves out hooks that can't be started, such as its own examples.
async fn is_program(file: &Path) -> bool {
    let Ok(found) = fs::metadata(file).await else { return false };
    #[cfg(unix)]
    let can_start = std::os::unix::fs::PermissionsExt::mode(&found.permissions()) & 0o111 != 0;
    #[cfg(not(unix))]
    let can_start = true;
    found.is_file() && can_start
}

fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}
