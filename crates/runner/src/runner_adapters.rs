//! The programs that a harness with limits consists of. They are outside of what it may change, or an agent could
//! change what later runs without limits.

use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};

use huxflux_harness::Harness;
use huxflux_kernel::{Error, Result};
use tokio::{fs, process::Command, time::timeout};

use crate::runner_commands::Setup;

const DOWNLOAD: Duration = Duration::from_mins(5);

/// `npx` downloads a program to a folder that it runs from the next time, so an agent may not write there. This
/// installs the same version in a folder of its own.
pub(crate) async fn adapter(setup: &Setup, harness: &Harness) -> Result<Harness> {
    let package = harness.arguments.last().filter(|_| Path::new(&harness.program).ends_with("npx"));
    let Some(package) = package else { return Ok(harness.clone()) };
    let (name, _) = package.rsplit_once('@').filter(|(name, _)| !name.is_empty()).ok_or_else(|| {
        Error::invalid("invalid_harness", format!("{} needs an exact version of {package}.", harness.title))
    })?;
    let command = name.rsplit('/').next().unwrap_or(name);
    let folder = setup.home.join("adapters").join(package.replace(['/', '@'], "_"));
    let program = folder.join("node_modules/.bin").join(command);
    if !fs::try_exists(&program).await? {
        install(setup, harness, package, &folder).await?;
    }
    if !fs::try_exists(&program).await? {
        let text = format!("{package} has no program called {command}.");
        return Err(Error::conflict("harness_missing", text));
    }
    let program = program.to_string_lossy().into_owned();
    Ok(Harness { program, arguments: Vec::new(), ..harness.clone() })
}

async fn install(setup: &Setup, harness: &Harness, package: &str, folder: &Path) -> Result<()> {
    let failed = |why: &str| {
        let text =
            format!("{package}, which connects {} with Huxflux, can't be installed: {why}", harness.title);
        Error::conflict("harness_missing", text)
    };
    let adapters = setup.home.join("adapters");
    fs::create_dir_all(&adapters).await?;
    // Two agents can start at once, and an interrupted download must not look like a finished one.
    let new = tempfile::Builder::new().prefix("new").tempdir_in(&adapters)?;
    let npm = setup.path.iter().map(|folder| folder.join("npm")).find(|path| path.is_file());
    let mut command = Command::new(npm.ok_or_else(|| failed("npm is missing. Install Node.js."))?);
    command
        .args(["install", "--omit=optional", "--ignore-scripts", "--no-audit", "--no-fund", "--prefix"])
        .args([new.path().as_os_str(), package.as_ref()])
        .env("PATH", std::env::join_paths(&setup.path)?)
        .stdin(Stdio::null())
        .kill_on_drop(true);
    let output = timeout(DOWNLOAD, command.output()).await.map_err(|_| failed("it took too long."))??;
    if !output.status.success() {
        return Err(failed(String::from_utf8_lossy(&output.stderr).trim()));
    }
    // Fails if another one was faster, and then that one is used.
    fs::rename(new.path(), folder).await.ok();
    Ok(())
}

/// The folder that has to be visible for a program to work: with its libraries, but not everything of the user.
pub(crate) async fn program_folder(program: &str, home: &Path) -> Option<PathBuf> {
    let real = fs::canonicalize(program).await.ok()?;
    let folder = folder_of(&real);
    // Such as `~/bin` or `~/.local/bin`, which hold more than this program.
    let is_too_much = |folder: &Path| home.starts_with(folder) || folder == home.join(".local");
    Some(if is_too_much(folder) { real } else { folder.into() })
}

fn folder_of(program: &Path) -> &Path {
    let modules = program.ancestors().filter(|folder| folder.ends_with("node_modules")).last();
    let folder = modules.unwrap_or(program).parent().unwrap_or(program);
    // `x/bin/program` has its libraries in `x/lib`.
    if folder.ends_with("bin") || folder.ends_with("lib") {
        folder.parent().unwrap_or(folder)
    } else {
        folder
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_program_comes_with_its_libraries() {
        for (program, folder) in [
            ("/h/.nvm/v22/bin/node", "/h/.nvm/v22"),
            ("/h/.nvm/v22/lib/node_modules/@google/cli/node_modules/x/index.js", "/h/.nvm/v22"),
            ("/h/.huxflux/adapters/a_1/node_modules/a/index.js", "/h/.huxflux/adapters/a_1"),
            ("/h/.local/share/claude/versions/2.1", "/h/.local/share/claude/versions"),
        ] {
            assert_eq!(folder_of(Path::new(program)), Path::new(folder), "{program}");
        }
    }

    #[tokio::test]
    async fn a_program_among_others_is_shown_alone() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path().canonicalize().unwrap();
        for name in ["bin", ".local/bin"] {
            fs::create_dir_all(home.join(name)).await.unwrap();
            let program = home.join(name).join("agent");
            fs::write(&program, "").await.unwrap();
            assert_eq!(program_folder(program.to_str().unwrap(), &home).await, Some(program));
        }
    }
}
