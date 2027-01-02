//! What can be said about a repository before anybody works in it.

use std::{cmp::Reverse, io::ErrorKind, path::Path};

use huxflux_kernel::{Error, Result};
use huxflux_protocol::{CheckFolder, LineList, ListLines, RepositoryLine};
use huxflux_vcs::Capability;
use tokio::fs;

use crate::runner_workspaces::{Workspaces, no_copy};

const MOST_LINES: usize = 500;

/// Opens it too, because a system can keep programs out of some folders.
pub(crate) async fn check_folder(CheckFolder { folder }: CheckFolder) -> Result<()> {
    match fs::read_dir(&folder).await {
        Ok(_) => Ok(()),
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => Err(
            Error::not_found("folder_missing", format!("There is no folder at {folder} on this machine.")),
        ),
        Err(error) => {
            tracing::warn!("a folder that the user chose can't be opened: {error}");
            Err(Error::denied("folder_closed", why_closed(&folder, error.kind())))
        }
    }
}

/// In words for the user, so without the system's number of the error.
fn why_closed(folder: &str, kind: ErrorKind) -> String {
    let why = if kind == ErrorKind::PermissionDenied { " This computer doesn't allow it." } else { "" };
    format!("Huxflux can't open the folder at {folder}.{why}")
}

impl Workspaces {
    /// From the copy here if there is one, and otherwise from where the repository is.
    pub(crate) async fn list_lines(&self, wanted: ListLines) -> Result<LineList> {
        let folder = self.place(&wanted.repository).await?;
        let lines = if fs::try_exists(&folder).await? {
            let system = self.tools.systems.detect(&folder).await?;
            if wanted.fetch && system.can(Capability::Download) {
                let in_use = self.lock_for(&folder);
                let _turn = in_use.lock().await;
                system.fetch(&folder, None).await?;
            }
            system.lines(&folder).await?
        } else {
            let url = wanted.repository.url.ok_or_else(no_copy)?;
            self.tools.systems.for_downloads()?.lines_at(&url, Path::new("/")).await?
        };
        Ok(chosen(lines, &wanted.text, wanted.limit.min(MOST_LINES)))
    }
}

fn chosen(mut lines: Vec<RepositoryLine>, text: &str, limit: usize) -> LineList {
    let text = text.trim().to_lowercase();
    lines.retain(|line| line.name.to_lowercase().contains(&text));
    lines.sort_by(|a, b| {
        let key = |line: &RepositoryLine| (Reverse(line.is_main), Reverse(line.changed_at_ms));
        key(a).cmp(&key(b)).then_with(|| a.name.cmp(&b.name))
    });
    let left_out = lines.len().saturating_sub(limit);
    lines.truncate(limit);
    LineList { lines, left_out }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_closed_folder_is_explained_in_words() {
        let why = why_closed("/secret", std::io::Error::from_raw_os_error(13).kind());
        assert_eq!(why, "Huxflux can't open the folder at /secret. This computer doesn't allow it.");
        assert_eq!(why_closed("/odd", ErrorKind::Other), "Huxflux can't open the folder at /odd.");
    }

    #[test]
    fn the_main_line_comes_first_and_then_the_newest() {
        let line = |name: &str, is_main, changed_at_ms| RepositoryLine {
            name: name.into(),
            is_main,
            only_here: false,
            changed_at_ms,
        };
        let all = vec![line("old", false, Some(1)), line("New", false, Some(9)), line("main", true, Some(5))];
        let names = |list: LineList| list.lines.into_iter().map(|line| line.name).collect::<Vec<_>>();
        assert_eq!(names(chosen(all.clone(), "", 9)), ["main", "New", "old"]);
        assert_eq!(names(chosen(all.clone(), " ne", 9)), ["New"]);
        assert_eq!(chosen(all, "", 1).left_out, 2);
        let without_time = vec![line("b", false, None), line("a", false, None)];
        assert_eq!(names(chosen(without_time, "", 9)), ["a", "b"]);
    }
}
