//! Keeps the hub informed about the changed files of the workspaces that someone looks at.

use std::{
    collections::{BTreeSet, HashMap},
    sync::{Arc, Mutex},
    time::Duration,
};

use async_trait::async_trait;
use huxflux_kernel::{Error, Result, WorkspaceId};
use huxflux_protocol::{Failure, WORKSPACE_CHANGES, WorkspaceChanges};
use huxflux_vcs::{Change, Revision};
use huxflux_watcher::{Changed, Ignore, Reach, Tree, Watch};
use tokio::{
    sync::Semaphore,
    time::{Instant, sleep, timeout, timeout_at},
};
use tokio_util::task::AbortOnDropHandle;

use crate::{
    runner_buffer::Write,
    runner_change_list::ChangeList,
    runner_commands::{Tools, failure, lock},
    runner_lines::Followed,
};

/// Read once nothing changed for this long.
const PAUSE: Duration = Duration::from_millis(100);
/// Read at least this often while changes go on.
const LONGEST_WAIT: Duration = Duration::from_secs(1);
/// When reading failed, or this machine can't watch files.
const AGAIN: Duration = Duration::from_secs(5);
const READS_AT_ONCE: usize = 3;

pub(crate) struct Changes {
    reader: Arc<Reader>,
    running: Mutex<HashMap<WorkspaceId, Running>>,
}

struct Running {
    list: SharedList,
    _task: AbortOnDropHandle<()>,
}

/// Locked while the files are read and until the result is on its way, so reports are never out of order.
type SharedList = Arc<tokio::sync::Mutex<ChangeList>>;

struct Reader {
    tools: Arc<Tools>,
    reads: Semaphore,
}

struct Watched {
    tree: Tree,
    /// Those that decide what has changed, besides the workspace's own.
    others: Watch,
}

impl Changes {
    pub(crate) fn new(tools: Arc<Tools>) -> Self {
        let reader = Reader { tools, reads: Semaphore::new(READS_AT_ONCE) };
        Self { reader: Arc::new(reader), running: Mutex::default() }
    }

    /// Reports the whole list first, also if it was followed before.
    pub(crate) fn follow(&self, of: Followed) {
        let (id, place) = (of.id, Arc::new(of));
        let (list, reader) = (SharedList::default(), Arc::clone(&self.reader));
        let own = Arc::clone(&list);
        let task = tokio::spawn(async move { reader.follow(place, &own).await });
        lock(&self.running).insert(id, Running { list, _task: AbortOnDropHandle::new(task) });
    }

    pub(crate) fn stop(&self, id: WorkspaceId) {
        lock(&self.running).remove(&id);
    }

    /// Reports the whole list now. A failure is also reported, and returned.
    pub(crate) async fn read(&self, of: &Followed) -> Result<()> {
        let list = lock(&self.running).get(&of.id).map(|running| Arc::clone(&running.list));
        let list = list.unwrap_or_default();
        list.lock().await.report_all();
        self.reader.read(of, &list, None, None).await
    }
}

impl Reader {
    async fn follow(&self, place: Arc<Followed>, list: &SharedList) {
        loop {
            // Watched before it is read, so that no change falls between the two.
            let (watched, delayed) = match self.watch(&place).await {
                Ok(watched) => (Some(watched), None),
                Err(error) => (None, Some(failure(&error))),
            };
            let read = self.read(&place, list, None, delayed).await;
            let pause = if let (Some(watched), Ok(())) = (watched, read) {
                // Ends when something fails. What it was shows when everything starts over.
                self.refresh(&place, list, watched).await.err();
                LONGEST_WAIT
            } else {
                AGAIN
            };
            sleep(pause).await;
        }
    }

    async fn watch(&self, place: &Arc<Followed>) -> Result<Watched> {
        let watcher = &self.tools.setup.watcher;
        let others = watcher.watch(place.system.change_files(&place.workspace).await?).await?;
        let ignore: Arc<dyn Ignore> = Arc::<Followed>::clone(place);
        let tree = watcher.tree(&place.workspace.folder, Reach::best(), ignore).await?;
        Ok(Watched { tree, others })
    }

    async fn refresh(&self, place: &Arc<Followed>, list: &SharedList, mut watched: Watched) -> Result<()> {
        loop {
            // A slow hub gets fewer reports, instead of more and more that wait.
            self.tools.buffer.until_acknowledged().await?;
            let others = settled(&watched).await;
            if others {
                let files = place.system.change_files(&place.workspace).await?;
                watched.others = self.tools.setup.watcher.watch(files).await?;
                watched.tree.ask_again().await?;
            }
            let changed = watched.tree.take().await?;
            let rules_changed = match &changed {
                Changed::Paths(paths) => paths.iter().any(|path| place.system.sets_rules(path)),
                Changed::Everything => false,
            };
            if rules_changed {
                watched.tree.start_over().await?;
            }
            let paths = match changed {
                Changed::Paths(paths) if !others && !rules_changed => Some(paths),
                _ => None,
            };
            if paths.as_ref().is_some_and(BTreeSet::is_empty) {
                continue;
            }
            self.read(place, list, paths, None).await?;
        }
    }

    /// The only way to know what has changed. `changed` limits it to what can be different.
    async fn read(
        &self,
        place: &Followed,
        list: &SharedList,
        changed: Option<BTreeSet<String>>,
        delayed: Option<Failure>,
    ) -> Result<()> {
        let mut list = list.lock().await;
        let scope = if let Some(changed) = changed { list.scope(changed) } else { None };
        let files = {
            let _place = self.reads.acquire().await.map_err(Error::internal)?;
            changes(place, scope).await
        };
        match files {
            Ok((base, paths, files)) => {
                self.report(list.update(place.id, base, files, paths.as_deref(), delayed)).await
            }
            Err(error) => {
                self.report(list.fail(place.id, failure(&error))).await?;
                Err(error)
            }
        }
    }

    async fn report(&self, changes: Option<WorkspaceChanges>) -> Result<()> {
        let Some(changes) = changes else { return Ok(()) };
        let data = serde_json::to_value(changes)?;
        self.tools.buffer.add(Write::Event { kind: WORKSPACE_CHANGES, data }).await
    }
}

async fn changes(
    Followed { system, workspace, .. }: &Followed,
    scope: Option<(Revision, Vec<String>)>,
) -> Result<(Revision, Option<Vec<String>>, Vec<Change>)> {
    let (base, paths) = match scope {
        Some((base, paths)) => (base, Some(paths)),
        None => (system.state(workspace).await?.base, None),
    };
    let files = system.changes(workspace, &base, paths.as_deref()).await?;
    Ok((base, paths, files))
}

#[async_trait]
impl Ignore for Followed {
    async fn ignored(&self, folders: &[String]) -> Result<Vec<String>> {
        self.system.ignored(&self.workspace, folders).await
    }
}

/// Waits for a change and until no more follow, but not for long. True if one of `others` changed.
async fn settled(watched: &Watched) -> bool {
    let next = || async {
        tokio::select! {
            () = watched.tree.changed() => false,
            () = watched.others.changed() => true,
        }
    };
    next().await | settle(next).await
}

async fn settle<F: Future<Output = bool>>(next: impl Fn() -> F) -> bool {
    let latest = Instant::now() + LONGEST_WAIT;
    let mut others = false;
    while let Ok(Ok(is_other)) = timeout_at(latest, timeout(PAUSE, next())).await {
        others |= is_other;
    }
    others
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    async fn time_with_changes_every(gap: u64, count: u32) -> (Duration, bool) {
        let (start, left) = (Instant::now(), Cell::new(count));
        let others = settle(|| async {
            if left.get() == 0 {
                std::future::pending::<()>().await;
            }
            left.set(left.get() - 1);
            sleep(Duration::from_millis(gap)).await;
            left.get() == 1
        })
        .await;
        (start.elapsed(), others)
    }

    #[tokio::test(start_paused = true)]
    async fn changes_are_read_after_a_pause_or_a_second() {
        for (gap, count, expected) in
            [(50, 0, (100, false)), (50, 3, (250, true)), (200, 9, (100, false)), (99, 9000, (1000, false))]
        {
            let (took, others) = time_with_changes_every(gap, count).await;
            assert!(took.as_millis().abs_diff(expected.0) <= 2, "{gap} ms: {took:?}, not {expected:?}");
            assert_eq!(others, expected.1, "{gap} ms");
        }
    }
}
