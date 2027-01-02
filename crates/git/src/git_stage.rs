use std::{ffi::OsString, path::Path, time::Duration};

use huxflux_kernel::Result;
use tokio::fs;

use crate::git_command::{Answer, IGNORE_NESTED, ask_with, failed};

/// Puts the files as they are now into the index that `variables` point to, or into the workspace's own, and returns what
/// it left out. `git add` would run programs that nested repositories name, and an agent can write those.
pub(crate) async fn stage(
    folder: &Path,
    variables: &[(&str, OsString)],
    largest_new: Option<u64>,
    limit: Duration,
) -> Result<Vec<String>> {
    let run = async |arguments: &[&str], input| -> Result<Answer> {
        let answer = ask_with(folder, arguments, input, variables, limit).await?;
        if answer.succeeded { Ok(answer) } else { Err(failed(&answer)) }
    };
    // First, so that a file can take the place of a folder.
    let mut paths = run(&["diff-files", "--name-only", IGNORE_NESTED, "-z"], Vec::new()).await?.output;
    let new = run(&["ls-files", "--others", "--exclude-standard", "-z"], Vec::new()).await?;
    let mut left_out = Vec::new();
    for path in new.output.split(|byte| *byte == 0).filter(|path| !path.is_empty()) {
        // Another repository.
        if path.ends_with(b"/") {
            left_out.push(String::from_utf8_lossy(path).into_owned());
            continue;
        }
        let name = String::from_utf8_lossy(path);
        let file = fs::symlink_metadata(folder.join(&*name)).await;
        if largest_new.is_none_or(|largest| file.is_ok_and(|file| file.len() <= largest)) {
            paths.extend(path);
            paths.push(0);
        } else {
            left_out.push(name.into_owned());
        }
    }
    if !paths.is_empty() {
        run(&["update-index", "--add", "--remove", "-z", "--stdin"], paths).await?;
    }
    Ok(left_out)
}
