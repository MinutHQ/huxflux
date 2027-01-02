//! Pictures of an agent's browser on their way to the hub. They are fetched like the files of an artifact, but never lie
//! in the agent's workspace, where they would be part of its work.

use std::{
    collections::HashMap,
    io::{Seek, Write},
    sync::{Arc, Mutex},
};

use huxflux_kernel::{CommandId, Error, Result, WorkspaceId};
use huxflux_protocol::{CollectFiles, CollectedFile, CollectedFiles};
use tokio::task::spawn_blocking;

use crate::{runner_commands::lock, runner_files::server, runner_setup::Setup};

const NAME: &str = "screenshot.png";

#[derive(Clone, Default)]
pub(crate) struct Shots(Arc<Mutex<HashMap<String, Held>>>);

struct Held {
    workspace: WorkspaceId,
    content: Arc<[u8]>,
}

/// It can be fetched while this exists.
pub(crate) struct Shot {
    /// Stands for its path. No agent can guess it, and it would only find its own.
    pub(crate) path: String,
    shots: Shots,
}

impl Drop for Shot {
    fn drop(&mut self) {
        lock(&self.shots.0).remove(&self.path);
    }
}

impl Shots {
    pub(crate) fn hold(&self, workspace: WorkspaceId, content: Vec<u8>) -> Shot {
        let path = format!("screenshot:{}", CommandId::generate());
        lock(&self.0).insert(path.clone(), Held { workspace, content: content.into() });
        Shot { path, shots: self.clone() }
    }

    pub(crate) fn find(&self, wanted: &CollectFiles) -> Result<Option<Arc<[u8]>>> {
        let [path] = wanted.paths.as_slice() else { return Ok(None) };
        let all = lock(&self.0);
        let held = all.get(path).filter(|held| held.workspace == wanted.workspace);
        if held.is_some_and(|held| held.content.len() as u64 > wanted.max_bytes) {
            return Err(Error::invalid("too_large", "This picture is larger than an artifact may be."));
        }
        Ok(held.map(|held| Arc::clone(&held.content)))
    }
}

pub(crate) async fn send(setup: &Setup, content: Arc<[u8]>) -> Result<CollectedFiles> {
    // It has no name on the disk, and is gone when it is closed.
    let file = spawn_blocking(move || {
        let mut file = tempfile::tempfile()?;
        file.write_all(&content)?;
        file.rewind().map(|()| file)
    });
    let (hash, _) = server(setup)?.upload(&mut file.await??.into()).await?;
    Ok(CollectedFiles { files: vec![CollectedFile { path: NAME.into(), hash }] })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_its_own_workspace_finds_a_picture_and_only_until_it_is_sent() {
        let (shots, workspace) = (Shots::default(), WorkspaceId::generate());
        let shot = shots.hold(workspace, vec![1, 2]);
        let within = |workspace, paths: &[&str], max_bytes| {
            let paths = paths.iter().map(ToString::to_string).collect();
            let wanted = CollectFiles { workspace, paths, max_files: 1, max_bytes, hidden: Vec::new() };
            shots.find(&wanted).map(|found| found.map(|found| found.len()))
        };
        let find = |workspace, paths: &[&str]| within(workspace, paths, 2).unwrap();
        assert_eq!(find(workspace, &[&shot.path]), Some(2));
        assert_eq!(find(WorkspaceId::generate(), &[&shot.path]), None);
        assert_eq!(find(workspace, &[&shot.path, "a"]), None);
        assert_eq!(within(workspace, &[&shot.path], 1).unwrap_err().code(), "too_large");
        let path = shot.path.clone();
        drop(shot);
        assert_eq!(find(workspace, &[&path]), None);
    }
}
