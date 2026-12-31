//! Whether something that was started here still runs, as the operating system says.

use std::{collections::BTreeMap, path::PathBuf};

use huxflux_kernel::{Error, Result, SpoolId};
use tokio::fs;

/// Whatever inherits it was started by an agent, a terminal or a setup script, also if it cut itself loose.
const MARK: &str = "HUXFLUX_STARTED_BY";

pub(crate) struct Processes {
    /// Several runners can share a computer.
    pub(crate) runner: SpoolId,
    /// What works in there belongs to an agent, even without the mark.
    pub(crate) workspaces: PathBuf,
}

#[derive(Debug, PartialEq, Eq)]
struct Process {
    parent: u32,
    has_ended: bool,
}

impl Processes {
    /// For the environment of every program that is started for somebody.
    pub(crate) fn mark(&self) -> (String, String) {
        (MARK.to_owned(), self.runner.to_string())
    }

    /// `waiting_shells` don't count by themselves, but what they started does. An error means that nobody knows.
    ///
    /// A program that gave up its user, its environment and its folder isn't found.
    pub(crate) async fn still_run(&self, waiting_shells: &[u32]) -> Result<bool> {
        let all = processes().await?;
        let own = std::process::id();
        for (id, process) in &all {
            if process.has_ended || *id == own || waiting_shells.contains(id) {
                continue;
            }
            if is_below(&all, *id, own) || self.is_marked(*id).await {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Those of other users can't be read. One that has just ended neither.
    async fn is_marked(&self, id: u32) -> bool {
        if fs::read_link(format!("/proc/{id}/cwd")).await.is_ok_and(|at| at.starts_with(&self.workspaces)) {
            return true;
        }
        let environment = fs::read(format!("/proc/{id}/environ")).await.unwrap_or_default();
        let (name, value) = self.mark();
        let mark = format!("{name}={value}");
        environment.split(|byte| *byte == 0).any(|one| one.starts_with(mark.as_bytes()))
    }
}

/// Without a folder and at most 15 bytes long.
pub(crate) async fn name_of(process: u32) -> Option<String> {
    let name = fs::read_to_string(format!("/proc/{process}/comm")).await.ok()?;
    Some(name.trim_end().to_owned())
}

async fn processes() -> Result<BTreeMap<u32, Process>> {
    let unknown = || Error::conflict("not_supported", "This system doesn't say which programs run.");
    let mut folder = fs::read_dir("/proc").await.map_err(|_| unknown())?;
    let mut all = BTreeMap::new();
    while let Some(entry) = folder.next_entry().await? {
        let Some(id) = entry.file_name().to_str().and_then(|name| name.parse().ok()) else { continue };
        // Fails if it has just ended.
        let Ok(stat) = fs::read_to_string(entry.path().join("stat")).await else { continue };
        all.insert(id, read(&stat).ok_or_else(unknown)?);
    }
    if all.contains_key(&std::process::id()) { Ok(all) } else { Err(unknown()) }
}

/// The name comes first, and can have spaces and brackets itself.
fn read(stat: &str) -> Option<Process> {
    let mut rest = stat.rsplit_once(')')?.1.split_whitespace();
    let has_ended = matches!(rest.next()?, "Z" | "X");
    Some(Process { parent: rest.next()?.parse().ok()?, has_ended })
}

fn is_below(all: &BTreeMap<u32, Process>, id: u32, top: u32) -> bool {
    let mut at = id;
    // They were not read at the same moment, so there could be a circle.
    for _ in 0..all.len() {
        match all.get(&at) {
            Some(process) if process.parent == top => return true,
            Some(process) => at = process.parent,
            None => return false,
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_can_not_pretend_to_be_something_else() {
        let ended = |parent, has_ended| Some(Process { parent, has_ended });
        assert_eq!(read("12 (sh) S 7 12 12 0"), ended(7, false));
        assert_eq!(read("12 (a) Z 1 (b) S 7 12"), ended(7, false));
        assert_eq!(read("12 (sh) Z 7 12 12 0"), ended(7, true));
        assert_eq!(read("12 sh"), None);
    }

    #[test]
    fn what_was_started_by_something_below_is_below_too() {
        let tree = [(2, 1), (3, 2), (4, 3), (5, 1), (6, 7), (7, 6)];
        let all = tree.map(|(id, parent)| (id, Process { parent, has_ended: false })).into();
        let below: Vec<_> = (1..=8).filter(|id| is_below(&all, *id, 2)).collect();
        assert_eq!(below, [3, 4]);
    }
}
