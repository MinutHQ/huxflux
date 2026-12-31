//! What doesn't count as a change, and which files decide that.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

use huxflux_kernel::Result;
use huxflux_vcs::Workspace;
use tokio::fs;

use crate::{
    git_command::{LOCAL, ask_about, failed, git},
    git_line::own_files,
    git_workspace::started_from,
};

/// Git leaves out folders that match a rule but have tracked files in them.
pub(crate) async fn ignored(top: &Path, folders: &[String]) -> Result<Vec<String>> {
    let mut found = Vec::new();
    let mut asked = HashSet::new();
    let mut repositories = HashMap::new();
    for folder in folders {
        // Git refuses to answer about what is inside another repository.
        if folder.split('/').any(|name| name == ".git") || is_nested(top, folder, &mut repositories).await? {
            found.push(folder.clone());
        } else {
            asked.insert(folder.as_str());
        }
    }
    if asked.is_empty() {
        return Ok(found);
    }
    let input = asked.iter().flat_map(|folder| ["./", folder, "\0"]).collect::<String>().into_bytes();
    // With the index, Git would compare every folder with every tracked file, and read `a*` as a pattern for those.
    let answer = ask_about(top, &["check-ignore", "--no-index", "-z", "--stdin"], input, LOCAL).await?;
    // Without a match it also fails, but says nothing.
    if !answer.succeeded && !answer.problem.is_empty() {
        return Err(failed(&answer));
    }
    if answer.output.is_empty() {
        return Ok(found);
    }
    let output = String::from_utf8_lossy(&answer.output);
    let mut matching: HashSet<&str> =
        output.split_terminator('\0').filter_map(|path| path.strip_prefix("./")).collect();
    let tracked = git(top, &["ls-files", "-z", "--cached"], LOCAL).await?;
    for path in String::from_utf8_lossy(&tracked.output).split_terminator('\0') {
        // A nested repository is tracked itself, without a file in it.
        matching.remove(path);
        for (end, _) in path.match_indices('/') {
            matching.remove(path.get(..end).unwrap_or(path));
        }
    }
    found.extend(matching.into_iter().map(Into::into));
    Ok(found)
}

pub(crate) async fn files(top: &Path, most: usize) -> Result<Vec<String>> {
    let arguments = ["ls-files", "-z", "--cached", "--others", "--exclude-standard", "--deduplicate"];
    let answer = git(top, &arguments, LOCAL).await?;
    let paths = answer.output.split(|byte| *byte == 0).filter(|path| !path.is_empty()).take(most);
    Ok(paths.map(|path| String::from_utf8_lossy(path).into_owned()).collect())
}

async fn is_nested(top: &Path, folder: &str, known: &mut HashMap<String, bool>) -> Result<bool> {
    for (end, _) in folder.match_indices('/') {
        let Some(above) = folder.get(..end) else { continue };
        if !known.contains_key(above) {
            let is_repository = fs::try_exists(top.join(above).join(".git")).await?;
            known.insert(above.into(), is_repository);
        }
        if known.get(above) == Some(&true) {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) async fn change_files(workspace: &Workspace) -> Result<Vec<PathBuf>> {
    let own = own_files(&workspace.folder).await?;
    let arguments = ["rev-parse", "--path-format=absolute", "--git-common-dir"];
    let shared = PathBuf::from(git(&workspace.folder, &arguments, LOCAL).await?.text());
    // `logs/HEAD` grows with every commit, switch and reset.
    let mut files: Vec<_> = ["index", "HEAD", "logs/HEAD"].iter().map(|name| own.join(name)).collect();
    let start = started_from(workspace).await?;
    let names = ["packed-refs", "reftable/tables.list", "info/exclude"].into_iter().chain(start.as_deref());
    files.extend(names.map(|name| shared.join(name)));
    Ok(files)
}
