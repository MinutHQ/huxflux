use std::{ffi::OsString, path::Path, time::Duration};

use huxflux_kernel::Result;
use tokio::fs;

use crate::git_command::{Answer, IGNORE_NESTED, ask_with, failed};

/// Puts the files as they are now into the index that `variables` point to, or into the workspace's own. `git add` would
/// look inside nested repositories, whose settings an agent can write, and run the programs that those name.
pub(crate) async fn stage(
    folder: &Path,
    variables: &[(&str, OsString)],
    largest_new: Option<u64>,
    limit: Duration,
) -> Result<()> {
    let run = async |arguments: &[&str], input| -> Result<Answer> {
        let answer = ask_with(folder, arguments, input, variables, limit).await?;
        if answer.succeeded { Ok(answer) } else { Err(failed(&answer)) }
    };
    // First, so that a file can take the place of a folder.
    let mut paths = run(&["diff-files", "--name-only", IGNORE_NESTED, "-z"], Vec::new()).await?.output;
    let new = run(&["ls-files", "--others", "--exclude-standard", "-z"], Vec::new()).await?;
    for path in new.output.split(|byte| *byte == 0).filter(|path| !path.is_empty()) {
        // Another repository.
        if path.ends_with(b"/") {
            continue;
        }
        let file = fs::symlink_metadata(folder.join(&*String::from_utf8_lossy(path))).await;
        if largest_new.is_none_or(|largest| file.is_ok_and(|file| file.len() <= largest)) {
            paths.extend(path);
            paths.push(0);
        }
    }
    if !paths.is_empty() {
        run(&["update-index", "--add", "--remove", "-z", "--stdin"], paths).await?;
    }
    Ok(())
}
